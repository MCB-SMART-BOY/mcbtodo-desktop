//! The Activity provides its private files directory and the exact preference
//! value. No request text, token, or migration report is written to logcat.
use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    objects::{JClass, JString},
};
use std::path::Path;

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_gpui_mobile_UpgradeActivity_nativePrepare<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    files: JString<'local>,
    request: JString<'local>,
) -> JString<'local> {
    env.with_env(|env| {
        let home = files.try_to_string(env)?;
        let input = request.try_to_string(env)?;
        let result = mcbtodo_android_owner::handoff(Path::new(&home), &input);
        JString::from_str(env, result)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}
