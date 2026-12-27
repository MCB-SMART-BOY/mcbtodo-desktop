//! Synthetic-package-only verification against actual NotificationManager
//! state. This never taps a notification or changes runtime permissions.
use super::*;
use crate::model::probe_content;
use jni::objects::{JObjectArray, JString};
use std::sync::atomic::{AtomicBool, Ordering};
const A: u64 = 11;
const B: u64 = A + (1u64 << 32);
static BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Status {
    Empty,
    Waiting,
    Receipt,
    Invalid,
}

fn extra(env: &mut Env, extras: &JObject, key: &str) -> Result<String> {
    let key = env.new_string(key)?;
    let value = call!(
        env,
        extras,
        "getCharSequence",
        "(Ljava/lang/String;)Ljava/lang/CharSequence;",
        &key
    )
    .l()?;
    if value.is_null() {
        return Ok(String::new());
    }
    let text = call!(env, &value, "toString", "()Ljava/lang/String;").l()?;
    JString::cast_local(env, text)?.try_to_string(env)
}
fn inspect(env: &mut Env, activity: &JObject, grant: bool) -> Result<Status> {
    let service = env.new_string("notification")?;
    let manager = call!(
        env,
        activity,
        "getSystemService",
        "(Ljava/lang/String;)Ljava/lang/Object;",
        &service
    )
    .l()?;
    let (api, permission) = permission(env, activity)?;
    let allowed = call!(env, &manager, "areNotificationsEnabled", "()Z").z()? && permission;
    if allowed != grant {
        return Ok(Status::Invalid);
    }
    let array = call!(
        env,
        &manager,
        "getActiveNotifications",
        "()[Landroid/service/notification/StatusBarNotification;"
    )
    .l()?;
    let entries = JObjectArray::<JObject>::cast_local(env, array)?;
    match entries.len(env)? {
        0 => return Ok(Status::Empty),
        1 => {}
        _ => return Ok(Status::Invalid),
    }
    let item = entries.get_element(env, 0)?;
    let id = call!(env, &item, "getId", "()I").i()?;
    let package = call!(env, &item, "getPackageName", "()Ljava/lang/String;").l()?;
    let n = call!(
        env,
        &item,
        "getNotification",
        "()Landroid/app/Notification;"
    )
    .l()?;
    let channel = call!(env, &n, "getChannelId", "()Ljava/lang/String;").l()?;
    if JString::cast_local(env, package)?.try_to_string(env)?
        != "io.github.mcbsmartboy.mcbtodo.gpuiprobe"
        || JString::cast_local(env, channel)?.try_to_string(env)? != "local-work"
    {
        return Ok(Status::Invalid);
    }
    let actions = env
        .get_field(
            &n,
            jni_str!("actions"),
            jni_sig!("[Landroid/app/Notification$Action;"),
        )?
        .l()?;
    if !actions.is_null() && JObjectArray::<JObject>::cast_local(env, actions)?.len(env)? != 0 {
        return Ok(Status::Invalid);
    }
    let tap = env
        .get_field(
            &n,
            jni_str!("contentIntent"),
            jni_sig!("Landroid/app/PendingIntent;"),
        )?
        .l()?;
    let expected = launcher(env, activity, 0x24000000)?; // NO_CREATE | IMMUTABLE
    if tap.is_null()
        || expected.is_null()
        || !call!(env, &tap, "equals", "(Ljava/lang/Object;)Z", &expected).z()?
        || api >= 31 && !call!(env, &tap, "isImmutable", "()Z").z()?
    {
        return Ok(Status::Invalid);
    }
    let extras = env
        .get_field(&n, jni_str!("extras"), jni_sig!("Landroid/os/Bundle;"))?
        .l()?;
    let visibility = env
        .get_field(&n, jni_str!("visibility"), jni_sig!("I"))?
        .i()?;
    let title = extra(env, &extras, "android.title")?;
    let body = extra(env, &extras, "android.text")?;
    Ok(match probe_content(id, visibility, &title, &body) {
        Some(Work::Waiting) => Status::Waiting,
        Some(Work::Receipt) => Status::Receipt,
        None => Status::Invalid,
    })
}

fn stopped() -> bool {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).stopped()
}

fn require_background(target: &Weak<AndroidApp>) -> std::result::Result<(), &'static str> {
    // A denied notification is also absent in the foreground. Require the
    // move to succeed and observe the real lifecycle transition before timing.
    let (tx, rx) = mpsc::sync_channel(1);
    post(target.clone(), move |env, activity| {
        let moved = !stopped() && focused(env, activity)? && move_to_back(env, activity)?;
        let _ = tx.send(moved);
        Ok(())
    });
    if !rx.recv_timeout(Duration::from_secs(3)).unwrap_or(false) {
        return Err("test activity was not focused or could not move to background");
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if !Weak::ptr_eq(&current(), target) {
            return Err("test activity replaced before Stop");
        }
        if stopped() {
            log::info!("WorkProbe non-rotating Stop observed");
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    Err("no non-rotating Stop within 20s")
}

fn run(granted: bool) -> std::result::Result<(), &'static str> {
    use Status::*;
    let target = current();
    let read = |background: bool| {
        let (tx, rx) = mpsc::sync_channel(1);
        post(target.clone(), move |env, activity| {
            if stopped() != background {
                let _ = tx.send(Invalid);
                return Ok(());
            }
            let status = env.with_local_frame(64, |env| inspect(env, activity, granted))?;
            let _ = tx.send(status);
            Ok(())
        });
        rx.recv_timeout(Duration::from_secs(3)).unwrap_or(Invalid)
    };
    let quiet = |ms: u64, background: bool| {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(ms) {
            if read(background) != Empty {
                return Err("unexpected visibility, notification or permission state");
            }
            thread::sleep(Duration::from_millis(75));
        }
        Ok(())
    };
    let expect = |status: Status, background: bool| {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(6) {
            let seen = read(background);
            if status == seen {
                return Ok(());
            }
            if seen == Invalid {
                return Err("invalid visibility, notification or permission");
            }
            thread::sleep(Duration::from_millis(75));
        }
        Err("notification transition timeout")
    };
    report(A, 1);
    report(B, 2);
    quiet(2200, false)?;
    log::info!("WorkProbe foreground suppression passed");
    if !granted {
        require_background(&target)?;
        quiet(750, true)?;
        report(B, 0);
        quiet(2400, true)?;
        report(A, 0);
        log::info!("WorkProbe PASS denied");
        return Ok(());
    }
    report(B, 1);
    require_background(&target)?;
    quiet(900, true)?;
    report(A, 0);
    expect(Waiting, true)?;
    log::info!("WorkProbe 64-bit views passed");
    report(A, 2);
    expect(Receipt, true)?;
    report(B, 1);
    expect(Receipt, true)?;
    report(A, 0);
    expect(Empty, true)?;
    expect(Waiting, true)?;
    log::info!("WorkProbe priority and delayed rearm passed");
    report(B, 0);
    expect(Empty, true)?;
    report(A, 1);
    quiet(400, true)?;
    report(A, 0);
    quiet(2200, true)?;
    log::info!("WorkProbe fast completion passed");
    report(B, 2);
    expect(Receipt, true)?;
    report(B, 0);
    expect(Empty, true)?;
    log::info!("WorkProbe idle cancellation passed");
    report(A, 2);
    expect(Receipt, true)?;
    log::info!("WorkProbe TAP receipt now");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        let (tx, rx) = mpsc::sync_channel(1);
        post(target.clone(), move |env, activity| {
            let _ = tx.send(!stopped() && focused(env, activity)?);
            Ok(())
        });
        if rx.recv_timeout(Duration::from_secs(3)).unwrap_or(false) {
            expect(Empty, false)?;
            log::info!("WorkProbe PASS granted and foreground return");
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    Err("no tap return within 60s")
}

pub fn check_notifications(granted: bool) {
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    if thread::Builder::new()
        .name("notification-audit".into())
        .spawn(move || {
            if let Err(reason) = run(granted) {
                log::error!("WorkProbe FAIL {reason}");
            }
            report(A, 0);
            report(B, 0);
            BUSY.store(false, Ordering::Release);
        })
        .is_err()
    {
        BUSY.store(false, Ordering::Release);
        log::error!("WorkProbe FAIL thread unavailable");
    }
}
