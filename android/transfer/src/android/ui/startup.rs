//! Early setup and the running workbench use the same selectable, copyable
//! alert. Keep its lifetime independent of a workspace or transfer session.
use super::*;
use std::sync::OnceLock;

#[derive(Default)]
pub(in crate::android) struct Startup(OnceLock<Alert>);
struct Alert {
    activity: Object,
    window: Object,
    controls: Option<[Object; 2]>,
    reason: Diagnostic,
    closed: AtomicBool,
}

static DISPLAYED: Mutex<Weak<Startup>> = Mutex::new(Weak::new());

pub(in crate::android) fn show_startup(
    slot: &Arc<Startup>,
    env: &mut Env,
    activity: &JObject,
    reason: Diagnostic,
    bind: bool,
) -> Result<()> {
    let labels: &[&str] = if bind {
        &["关闭", "复制详情"]
    } else {
        &["关闭"]
    };
    let (window, buttons) = render(
        activity,
        env,
        "mcbtodo 启动失败",
        reason.details(),
        labels,
        bind,
    )?;
    let controls = if bind {
        Some(
            buttons
                .try_into()
                .map_err(|_| anyhow::anyhow!("missing controls"))?,
        )
    } else {
        None
    };
    let _ = slot.0.set(Alert {
        activity: env.new_global_ref(activity)?,
        window,
        controls,
        reason,
        closed: AtomicBool::new(false),
    });
    *DISPLAYED.lock().unwrap() = Arc::downgrade(slot);
    Ok(())
}

// If even onClick could not be registered, retain long-press selection.
// The framework's default positive button dismisses the dialog on its own.
pub(in crate::android) fn check_closed(slot: &Startup, env: &mut Env) -> Result<()> {
    if let Some(alert) = slot.0.get()
        && alert.controls.is_none()
        && !call!(env, alert.window.as_ref(), "isShowing", "()Z").z()?
        && !alert.closed.swap(true, Ordering::AcqRel)
    {
        call!(env, alert.activity.as_ref(), "finish", "()V");
    }
    Ok(())
}

pub(in crate::android) fn startup_click(
    env: &mut Env,
    activity: &JObject,
    button: &JObject,
) -> jni::errors::Result<bool> {
    let Some(slot) = DISPLAYED.lock().unwrap().upgrade() else {
        return Ok(false);
    };
    let Some(alert) = slot.0.get() else {
        return Ok(false);
    };
    if !env.is_same_object(activity, alert.activity.as_ref())? {
        return Ok(false);
    }
    let Some([close, copy]) = &alert.controls else {
        return Ok(true);
    };
    if alert.closed.load(Ordering::Acquire) {
        return Ok(true);
    }
    if env.is_same_object(button, copy.as_ref())? {
        let copied = copy_details(env, activity, alert.reason).is_ok();
        if !copied {
            env.exception_clear();
        }
        let notice = if copied {
            "已复制错误详情"
        } else {
            "无法复制，请长按选择文字"
        };
        if toast(env, activity, notice).is_err() {
            env.exception_clear();
        }
    } else if env.is_same_object(button, close.as_ref())? {
        alert.closed.store(true, Ordering::Release);
        if env
            .call_method(alert.window.as_ref(), js!("dismiss"), sig!("()V"), &[])
            .is_err()
        {
            env.exception_clear();
        }
        call!(env, activity, "finish", "()V");
    }
    Ok(true)
}

// Accept a closed category only. Never take the text from a View, an error,
// the clipboard, a handoff reply, a path or the current workspace.
fn copy_details(env: &mut Env, activity: &JObject, reason: Diagnostic) -> Result<()> {
    let service = env.new_string("clipboard")?;
    let clipboard = call!(
        env,
        activity,
        "getSystemService",
        "(Ljava/lang/String;)Ljava/lang/Object;",
        &service
    )
    .l()?;
    ensure!(!clipboard.is_null());
    let label = env.new_string("mcbtodo")?;
    let text = env.new_string(reason.details())?;
    let clip = env
        .call_static_method(
            js!("android/content/ClipData"),
            js!("newPlainText"),
            sig!("(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;"),
            &[(&label).into(), (&text).into()],
        )?
        .l()?;
    call!(
        env,
        &clipboard,
        "setPrimaryClip",
        "(Landroid/content/ClipData;)V",
        &clip
    );
    Ok(())
}

pub(in crate::android) fn toast(env: &mut Env, activity: &JObject, message: &str) -> Result<()> {
    let text = env.new_string(message)?;
    let toast = env
        .call_static_method(
            js!("android/widget/Toast"),
            js!("makeText"),
            sig!("(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;"),
            &[activity.into(), (&text).into(), 0i32.into()],
        )?
        .l()?;
    call!(env, &toast, "show", "()V");
    Ok(())
}
