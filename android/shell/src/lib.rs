//! A process-lived GPUI render thread hosts the original Desktop workbench.
mod upgrade;

use anyhow::{Context, Result, ensure};
use gpui_mobile::android::jni as mobile;
use jni::{jni_sig, jni_str, objects::JValue};
use mcbtodo_android_owner as android;
use mcbtodo_client::{desk::Desk, model::WorkspacePaths};
use std::path::Path;

fn startup_error(error: anyhow::Error) {
    let message = format!("{error:#}");
    log::error!("Desktop startup failed: {message}");
    if let Err(e) = mobile::with_env(|env| {
        let activity = mobile::activity(env)?;
        let message = env.new_string(&message).map_err(|e| e.to_string())?;
        env.call_method(
            &activity,
            jni_str!("gpuiStartupError"),
            jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&message)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }) {
        log::error!("Could not display startup error: {e}");
    }
}

fn background() {
    if let Err(error) = mobile::with_env(|env| {
        let activity = mobile::activity(env)?;
        env.call_method(&activity, jni_str!("gpuiBackground"), jni_sig!("()V"), &[])
            .map_err(|e| e.to_string())?;
        Ok(())
    }) {
        log::error!("Could not move task to background: {error}");
    }
}

fn notify(view: u64, state: i32) {
    if let Err(error) = mobile::with_env(|env| {
        let activity = mobile::activity(env)?;
        env.call_method(
            &activity,
            jni_str!("gpuiWorkState"),
            jni_sig!("(JI)V"),
            &[JValue::Long(view as i64), JValue::Int(state)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }) {
        log::warn!("Unable to update operation notification: {error}");
    }
}

fn backup() {
    if let Err(error) = mobile::with_env(|env| {
        let activity = mobile::activity(env)?;
        env.call_method(&activity, jni_str!("gpuiBackup"), jni_sig!("()V"), &[])
            .map_err(|e| e.to_string())?;
        Ok(())
    }) {
        log::warn!("Could not open the backup dialog: {error}");
    }
}

fn request_notifications() {
    if let Err(error) = mobile::with_env(|env| {
        let activity = mobile::activity(env)?;
        env.call_method(
            &activity,
            jni_str!("gpuiRequestNotifications"),
            jni_sig!("()V"),
            &[],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }) {
        log::warn!("Unable to request notification permission: {error}");
    }
}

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

use gpui_mobile::android::host;
use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    objects::{JObject, JString},
};
use std::{path::PathBuf, sync::Once};

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeStart<'a>(
    mut call: EnvUnowned<'a>,
    activity: JObject<'a>,
    directory: JString<'a>,
    create: bool,
) {
    call.with_env(|env| -> Result<(), jni::errors::Error> {
        mobile::set_host_activity(env, &activity).map_err(|e| {
            log::error!("Cannot register Activity: {e}");
            jni::errors::Error::NullPtr("Activity")
        })?;
        static START: Once = Once::new();
        START.call_once(|| {
            android_logger::init_once(
                android_logger::Config::default()
                    .with_max_level(log::LevelFilter::Info)
                    .with_tag("mcbtodo-desktop"),
            );
            mobile::install_panic_hook();
            mobile::set_error_reporter(|detail| {
                if let Some(message) = detail.strip_prefix("surface:") {
                    startup_error(anyhow::anyhow!("{message}"));
                }
            });
            let home = PathBuf::from(directory.to_string());
            host::start_with_assets(gpui_kit::assets::Assets, move |cx| {
                match open_local(&home, create) {
                    Ok(desk) => {
                        log::info!("Opening Desktop workbench with local SDK");
                        let opening = workbench::Opening {
                            week: true,
                            ..Default::default()
                        };
                        let host = workbench::AndroidHost {
                            background,
                            notify,
                            request_notifications,
                            backup,
                        };
                        workbench::open_android(cx, desk, opening, host, startup_error);
                    }
                    Err(error) => startup_error(error),
                }
            });
        });
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeSurface<'a>(
    mut call: EnvUnowned<'a>,
    _: JObject<'a>,
    surface: JObject<'a>,
    density: f32,
) {
    call.with_env(|env| -> Result<(), jni::errors::Error> {
        if surface.is_null() {
            host::surface_destroyed();
        } else {
            // SAFETY: SurfaceHolder gives us a valid android.view.Surface in this
            // callback. from_surface acquires a separate reference for GPUI.
            let window = unsafe {
                ndk::native_window::NativeWindow::from_surface(
                    env.get_raw().cast(),
                    surface.as_raw().cast(),
                )
            }
            .ok_or(jni::errors::Error::NullPtr("Surface"))?;
            host::surface_created(window, density);
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeActive<'a>(
    mut call: EnvUnowned<'a>,
    _: JObject<'a>,
    active: bool,
) {
    call.with_env(|_| -> Result<(), jni::errors::Error> {
        if active {
            host::resumed();
        } else {
            host::paused();
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeTouch<'a>(
    mut call: EnvUnowned<'a>,
    _: JObject<'a>,
    action: i32,
    id: i32,
    x: f32,
    y: f32,
) -> bool {
    call.with_env(|_| -> Result<bool, jni::errors::Error> {
        Ok(host::motion_event(
            action as u32,
            0,
            &[host::Pointer { id, x, y }],
        ))
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_gpui_mobile_GpuiActivity_nativeKey<'a>(
    mut call: EnvUnowned<'a>,
    _: JObject<'a>,
    key: i32,
    action: i32,
    meta: i32,
) {
    call.with_env(|_| -> Result<(), jni::errors::Error> {
        host::key(key, action, meta);
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

// gpui-mobile links android-activity's NativeActivity glue on Android, which
// refers to this Rust ABI symbol even for a Java SurfaceView host. The only
// declared launcher uses nativeStart and never constructs a second GPUI App.
#[unsafe(no_mangle)]
fn android_main(_: android_activity::AndroidApp) {
    log::error!("This build requires GpuiActivity with a SurfaceView");
}
