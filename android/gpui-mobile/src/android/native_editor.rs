//! Framework EditText with a minimal, generated InputConnection callback bridge.
//! All View operations and observations run on Android's UI looper. The GPUI
//! thread only consumes immutable edits tagged with the current focus session.
use super::{host, jni as mobile};
use android_activity::AndroidApp;
use jni::{
    jni_sig as sig, jni_str as js,
    objects::{JObject, JValue as V},
    refs::Global,
    Env,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
type Result<T> = jni::errors::Result<T>;
type Ref = Global<JObject<'static>>;
struct Widget {
    field: Ref,
    manager: Ref,
    session: u64,
    retries: u8,
    visible: bool,
    binding: Option<Arc<connection::Binding>>,
}

mod connection;
pub use connection::register;
include!("native_editor/state.rs");

impl Widget {
    fn new(env: &mut Env) -> Result<Self> {
        let activity =
            mobile::activity(env).map_err(|_| jni::errors::Error::NullPtr("Activity"))?;
        let class = connection::input_class(env)?;
        let field = env.new_object(
            class,
            sig!("(Landroid/content/Context;)V"),
            &[V::Object(&activity)],
        )?;
        let params = env.new_object(
            js!("android/view/ViewGroup$LayoutParams"),
            sig!("(II)V"),
            &[V::Int(1), V::Int(1)],
        )?;
        env.call_method(&field, js!("setAlpha"), sig!("(F)V"), &[V::Float(0.)])?;
        env.call_method(&field, js!("setPadding"), sig!("(IIII)V"), &[V::Int(0); 4])?;
        env.call_method(
            &field,
            js!("setImportantForAccessibility"),
            sig!("(I)V"),
            &[V::Int(2)],
        )?;
        env.call_method(
            &field,
            js!("setImportantForAutofill"),
            sig!("(I)V"),
            &[V::Int(2)],
        )?;
        env.call_method(
            &field,
            js!("setSaveEnabled"),
            sig!("(Z)V"),
            &[V::Bool(false)],
        )?;
        env.call_method(
            &field,
            js!("setFocusableInTouchMode"),
            sig!("(Z)V"),
            &[V::Bool(true)],
        )?;
        env.call_method(
            &activity,
            js!("addContentView"),
            sig!("(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V"),
            &[V::Object(&field), V::Object(&params)],
        )?;
        let service = env.new_string("input_method")?;
        let manager = env
            .call_method(
                &activity,
                js!("getSystemService"),
                sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                &[V::Object(&service)],
            )?
            .l()?;
        Ok(Self {
            field: env.new_global_ref(field)?,
            manager: env.new_global_ref(manager)?,
            session: 0,
            retries: 0,
            visible: false,
            binding: None,
        })
    }
    fn update(
        &mut self,
        env: &mut Env,
        session: u64,
        kind: Option<i32>,
        restart_only: bool,
    ) -> Result<()> {
        self.session = session;
        self.visible = kind.is_some();
        self.binding = None;
        let field = &*self.field;
        if let Some(kind) = kind.filter(|_| !restart_only) {
            let ty = match kind {
                1 => 0x21,
                2 => 3,
                3 => 2,
                4 => 0x11,
                5 => 0x2002,
                _ => 0x20001,
            };
            env.call_method(field, js!("setInputType"), sig!("(I)V"), &[V::Int(ty)])?;
            env.call_method(
                field,
                js!("setImeOptions"),
                sig!("(I)V"),
                // NO_EXTRACT_UI | NO_FULLSCREEN | NO_PERSONALIZED_LEARNING.
                &[V::Int(0x13000000)],
            )?;
            self.retries = 6;
        }
        let value = env.new_string("")?;
        env.call_method(
            field,
            js!("setText"),
            sig!("(Ljava/lang/CharSequence;)V"),
            &[V::Object(&value)],
        )?;
        if self.visible {
            self.binding = Some(connection::Binding::bind(env, field, session)?);
            if restart_only {
                self.retries = 0;
                env.call_method(
                    &*self.manager,
                    js!("restartInput"),
                    sig!("(Landroid/view/View;)V"),
                    &[V::Object(field)],
                )?;
                return Ok(());
            }
            let focus = env
                .call_method(field, js!("requestFocus"), sig!("()Z"), &[])?
                .z()?;
            log::info!("IME focus={focus}");
        } else {
            let token = env
                .call_method(
                    field,
                    js!("getWindowToken"),
                    sig!("()Landroid/os/IBinder;"),
                    &[],
                )?
                .l()?;
            env.call_method(
                &*self.manager,
                js!("hideSoftInputFromWindow"),
                sig!("(Landroid/os/IBinder;I)Z"),
                &[V::Object(&token), V::Int(0)],
            )?;
            env.call_method(field, js!("clearFocus"), sig!("()V"), &[])?;
        }
        Ok(())
    }
    fn tick(&mut self, env: &mut Env) -> Result<()> {
        let f = &*self.field;
        if self.retries > 0 {
            self.retries -= 1;
            if self.retries == 5 {
                return Ok(());
            }
            env.call_method(
                &*self.manager,
                js!("restartInput"),
                sig!("(Landroid/view/View;)V"),
                &[V::Object(f)],
            )?;
            let served = env
                .call_method(
                    &*self.manager,
                    js!("showSoftInput"),
                    sig!("(Landroid/view/View;I)Z"),
                    &[V::Object(f), V::Int(0)],
                )?
                .z()?;
            if served {
                self.retries = 0
            }
            log::info!("IME show={served}");
        }
        if let Some(binding) = &self.binding {
            // Also observe hardware keys and newer platform overloads which can
            // edit the underlying Editable without the legacy callbacks.
            binding.sync(env)?;
        }
        Ok(())
    }
}
