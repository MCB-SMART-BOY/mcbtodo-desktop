//! Public framework clipboard APIs. Do not instantiate an application class.
use crate::android::jni::{self as mobile, JniExt};
use jni::{
    jni_sig as sig, jni_str as js,
    objects::{JObject, JValue as V},
    Env,
};

fn manager<'a>(env: &mut Env<'a>) -> Result<JObject<'a>, String> {
    let activity = mobile::activity(env)?;
    let service = env.new_string("clipboard").e()?;
    env.call_method(
        &activity,
        js!("getSystemService"),
        sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
        &[V::Object(&service)],
    )
    .and_then(|v| v.l())
    .e()
}
pub fn set_text(text: &str) -> Result<(), String> {
    mobile::with_env(|env| {
        let manager = manager(env)?;
        let label = env.new_string("mcbtodo").e()?;
        let value = env.new_string(text).e()?;
        let clip = env
            .call_static_method(
                js!("android/content/ClipData"),
                js!("newPlainText"),
                sig!(
                    "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;"
                ),
                &[V::Object(&label), V::Object(&value)],
            )
            .and_then(|v| v.l())
            .e()?;
        env.call_method(
            &manager,
            js!("setPrimaryClip"),
            sig!("(Landroid/content/ClipData;)V"),
            &[V::Object(&clip)],
        )
        .e()?;
        Ok(())
    })
}
pub fn get_text() -> Result<Option<String>, String> {
    mobile::with_env(|env| {
        let manager = manager(env)?;
        let clip = env
            .call_method(
                &manager,
                js!("getPrimaryClip"),
                sig!("()Landroid/content/ClipData;"),
                &[],
            )
            .and_then(|v| v.l())
            .e()?;
        if clip.is_null()
            || env
                .call_method(&clip, js!("getItemCount"), sig!("()I"), &[])
                .and_then(|v| v.i())
                .e()?
                == 0
        {
            return Ok(None);
        }
        let item = env
            .call_method(
                &clip,
                js!("getItemAt"),
                sig!("(I)Landroid/content/ClipData$Item;"),
                &[V::Int(0)],
            )
            .and_then(|v| v.l())
            .e()?;
        let text = env
            .call_method(
                &item,
                js!("getText"),
                sig!("()Ljava/lang/CharSequence;"),
                &[],
            )
            .and_then(|v| v.l())
            .e()?;
        if text.is_null() {
            return Ok(None);
        }
        let value = env
            .call_method(&text, js!("toString"), sig!("()Ljava/lang/String;"), &[])
            .and_then(|v| v.l())
            .e()?;
        Ok(Some(mobile::get_string(env, &value)))
    })
}
pub fn has_text() -> Result<bool, String> {
    mobile::with_env(|env| {
        let manager = manager(env)?;
        env.call_method(&manager, js!("hasPrimaryClip"), sig!("()Z"), &[])
            .and_then(|v| v.z())
            .e()
    })
}
