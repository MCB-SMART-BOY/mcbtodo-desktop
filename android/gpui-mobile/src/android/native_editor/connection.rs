//! Generated classes contain only constructors and native method declarations.
//! Entering Android may re-enter another callback on the same UI looper. Never
//! hold the widget, connection or reducer lock across calls into the framework.
use super::*;
use crate::android::editor_diff::Text;
use jni::{errors::LogErrorAndDefault, objects::JClass, sys::jobject, EnvUnowned, NativeMethod};
use std::sync::Weak;

static ACTIVE: Mutex<Weak<Binding>> = Mutex::new(Weak::new());
pub(super) struct Binding {
    view: Ref,
    session: u64,
    link: Mutex<Option<Ref>>,
    text: Mutex<Text>,
}
impl Binding {
    pub(super) fn bind(env: &mut Env, view: &JObject, session: u64) -> Result<Arc<Self>> {
        let active = Arc::new(Self {
            view: env.new_global_ref(view)?,
            session,
            link: Mutex::default(),
            text: Mutex::default(),
        });
        *ACTIVE.lock().unwrap() = Arc::downgrade(&active);
        Ok(active)
    }
    fn current(env: &Env, object: &JObject, view: bool) -> Result<Option<Arc<Self>>> {
        let Some(active) = ACTIVE.lock().unwrap().upgrade() else {
            return Ok(None);
        };
        let same = if view {
            env.is_same_object(object, &*active.view)?
        } else {
            let link = active.link.lock().unwrap();
            let Some(link) = link.as_ref() else {
                return Ok(None);
            };
            env.is_same_object(object, link.as_ref())?
        };
        Ok(same.then_some(active))
    }
    fn emit(&self, kind: i32, value: String, start: usize, end: usize) {
        log::info!("IME kind={kind} utf16={}", value.encode_utf16().count());
        host::ime_event(self.session, kind, value, start, end)
    }
    fn editable<'a>(&self, env: &mut Env<'a>) -> Result<JObject<'a>> {
        env.call_method(
            &*self.view,
            js!("getText"),
            sig!("()Landroid/text/Editable;"),
            &[],
        )?
        .l()
    }
    pub(super) fn sync(&self, env: &mut Env) -> Result<()> {
        if self.text.lock().unwrap().editing() {
            return Ok(());
        }
        let text = self.editable(env)?;
        let start = env
            .call_static_method(
                js!("android/view/inputmethod/BaseInputConnection"),
                js!("getComposingSpanStart"),
                sig!("(Landroid/text/Spannable;)I"),
                &[V::Object(&text)],
            )?
            .i()?;
        let end = env
            .call_static_method(
                js!("android/view/inputmethod/BaseInputConnection"),
                js!("getComposingSpanEnd"),
                sig!("(Landroid/text/Spannable;)I"),
                &[V::Object(&text)],
            )?
            .i()?;
        let value = env
            .call_method(&text, js!("toString"), sig!("()Ljava/lang/String;"), &[])?
            .l()?;
        let value = mobile::get_string(env, &value);
        let cursor = env
            .call_method(&*self.view, js!("getSelectionEnd"), sig!("()I"), &[])?
            .i()?
            .max(0) as usize;
        let anchor = env
            .call_method(&*self.view, js!("getSelectionStart"), sig!("()I"), &[])?
            .i()?
            .max(0) as usize;
        let clear = start < 0 && !value.is_empty();
        let mut edits = Vec::new();
        {
            let mut state = self.text.lock().unwrap();
            state.observe(&value, start, end, anchor, cursor, |kind, text, a, b| {
                edits.push((kind, text, a, b))
            });
            if clear {
                *state = Text::default();
            }
        }
        for (kind, text, a, b) in edits {
            self.emit(kind, text, a, b)
        }
        if clear {
            // The workbench owns committed text. Leave only pre-edit in the proxy.
            env.call_method(&text, js!("clear"), sig!("()V"), &[])?;
        }
        Ok(())
    }
}

pub(super) fn input_class<'a>(env: &mut Env<'a>) -> Result<JClass<'a>> {
    mobile::find_app_class(env, "io.github.mcbsmartboy.mcbtodo.bridge.GpuiInput")
        .map_err(|_| jni::errors::Error::NullPtr("GpuiInput"))
}
fn connection_class<'a>(env: &mut Env<'a>) -> Result<JClass<'a>> {
    mobile::find_app_class(env, "io.github.mcbsmartboy.mcbtodo.bridge.GpuiConnection")
        .map_err(|_| jni::errors::Error::NullPtr("GpuiConnection"))
}
pub fn register() -> std::result::Result<(), String> {
    mobile::with_env(|env| register_methods(env).map_err(|e| e.to_string()))
}
fn register_methods(env: &mut Env) -> Result<()> {
    macro_rules! method {
        ($name:literal,$sig:literal,$f:ident) => {
            NativeMethod::from_raw_parts(js!($name), js!($sig), $f as *mut _)
        };
    }
    let input = input_class(env)?;
    let connection = connection_class(env)?;
    // SAFETY: declarations are instance methods from platform_dex::GpuiIme.
    // Each callback uses the system ABI, borrows all parameters for this JNI
    // frame and resolves errors and unwinding before returning to the VM.
    unsafe {
        env.register_native_methods(input,&[
            method!("onCreateInputConnection","(Landroid/view/inputmethod/EditorInfo;)Landroid/view/inputmethod/InputConnection;",create),
            method!("onKeyPreIme","(ILandroid/view/KeyEvent;)Z",pre_ime),
        ])?;
        env.register_native_methods(
            connection,
            &[
                method!("beginBatchEdit", "()Z", begin),
                method!("endBatchEdit", "()Z", end),
                method!("setComposingText", "(Ljava/lang/CharSequence;I)Z", compose),
                method!("setComposingRegion", "(II)Z", region),
                method!("finishComposingText", "()Z", finish),
                method!("commitText", "(Ljava/lang/CharSequence;I)Z", commit),
                method!("setSelection", "(II)Z", select),
                method!("deleteSurroundingText", "(II)Z", delete),
                method!("deleteSurroundingTextInCodePoints", "(II)Z", delete_points),
                method!("sendKeyEvent", "(Landroid/view/KeyEvent;)Z", send_key),
                method!("performEditorAction", "(I)Z", action),
            ],
        )?;
    }
    Ok(())
}

extern "system" fn create<'a>(
    mut raw: EnvUnowned<'a>,
    this: JObject<'a>,
    info: JObject<'a>,
) -> jobject {
    raw.with_env(|env|->Result<jobject>{
        let Some(binding)=Binding::current(env,&this,true)? else{return Ok(std::ptr::null_mut())};
        let inner=env.call_nonvirtual_method(&this,js!("android/widget/EditText"),js!("onCreateInputConnection"),sig!("(Landroid/view/inputmethod/EditorInfo;)Landroid/view/inputmethod/InputConnection;"),&[V::Object(&info)])?.l()?;
        if inner.is_null(){return Ok(std::ptr::null_mut())}
        let class=connection_class(env)?;
        let wrapper=env.new_object(class,sig!("(Landroid/view/inputmethod/InputConnection;Z)V"),&[V::Object(&inner),V::Bool(false)])?;
        *binding.link.lock().unwrap()=Some(env.new_global_ref(&wrapper)?);
        binding.text.lock().unwrap().restart_input();
        Ok(wrapper.into_raw())
    }).resolve::<LogErrorAndDefault>()
}
extern "system" fn pre_ime<'a>(
    mut raw: EnvUnowned<'a>,
    this: JObject<'a>,
    code: i32,
    event: JObject<'a>,
) -> bool {
    raw.with_env(|env| -> Result<bool> {
        if code == 4
            && env
                .call_method(&event, js!("getAction"), sig!("()I"), &[])?
                .i()?
                == 1
        {
            if let Some(binding) = Binding::current(env, &this, true)? {
                binding.text.lock().unwrap().done();
                binding.sync(env)?;
            }
        }
        env.call_nonvirtual_method(
            &this,
            js!("android/widget/EditText"),
            js!("onKeyPreIme"),
            sig!("(ILandroid/view/KeyEvent;)Z"),
            &[V::Int(code), V::Object(&event)],
        )?
        .z()
    })
    .resolve::<LogErrorAndDefault>()
}
macro_rules! forward {
    ($env:ident,$this:ident,$method:literal,$signature:literal $(,$arg:expr)*)=>{
        $env.call_nonvirtual_method($this,js!("android/view/inputmethod/InputConnectionWrapper"),js!($method),sig!($signature),&[$($arg),*])?.z()?
    };
}
macro_rules! edit {
    ($name:ident ($($arg:ident : $ty:ty),*) |$env:ident,$this:ident,$b:ident| $body:block)=>{
        extern "system" fn $name<'a>(mut raw:EnvUnowned<'a>,object:JObject<'a>,$($arg:$ty),*)->bool {
            raw.with_env(|$env|->Result<bool>{
                let $this=&object;
                let Some($b)=Binding::current($env,$this,false)? else{return Ok(false)};
                let result = $body;
                $b.sync($env)?;
                Ok(result)
            }).resolve::<LogErrorAndDefault>()
        }
    }
}
edit!(
    begin() | env,
    this,
    b | {
        let ok = forward!(env, this, "beginBatchEdit", "()Z");
        if ok {
            b.text.lock().unwrap().begin();
        }
        ok
    }
);
edit!(
    end() | env,
    this,
    b | {
        let ok = forward!(env, this, "endBatchEdit", "()Z");
        b.text.lock().unwrap().end();
        ok
    }
);
edit!(compose(value:JObject<'a>,cursor:i32) |env,this,b| {
    forward!(env,this,"setComposingText","(Ljava/lang/CharSequence;I)Z",V::Object(&value),V::Int(cursor))
});
edit!(region(a:i32,z:i32) |env,this,b| {
    forward!(env,this,"setComposingRegion","(II)Z",V::Int(a),V::Int(z))
});
edit!(
    finish() | env,
    this,
    b | { forward!(env, this, "finishComposingText", "()Z") }
);
edit!(commit(value:JObject<'a>,cursor:i32) |env,this,b| {
    forward!(env,this,"commitText","(Ljava/lang/CharSequence;I)Z",V::Object(&value),V::Int(cursor))
});
edit!(select(a:i32,z:i32) |env,this,b| {
    forward!(env,this,"setSelection","(II)Z",V::Int(a),V::Int(z))
});
fn erase<'a>(
    env: &mut Env<'a>,
    this: &JObject<'a>,
    b: &Binding,
    before: i32,
    after: i32,
    points: bool,
) -> Result<bool> {
    if before < 0 || after < 0 {
        return Ok(false);
    }
    let text = b.editable(env)?;
    if env
        .call_method(&text, js!("length"), sig!("()I"), &[])?
        .i()?
        == 0
    {
        b.emit(
            if points { 3 } else { 2 },
            String::new(),
            before as usize,
            after as usize,
        );
        Ok(true)
    } else if points {
        Ok(forward!(
            env,
            this,
            "deleteSurroundingTextInCodePoints",
            "(II)Z",
            V::Int(before),
            V::Int(after)
        ))
    } else {
        Ok(forward!(
            env,
            this,
            "deleteSurroundingText",
            "(II)Z",
            V::Int(before),
            V::Int(after)
        ))
    }
}
edit!(delete(a:i32,z:i32) |env,this,b| {erase(env,this,&b,a,z,false)?});
edit!(delete_points(a:i32,z:i32) |env,this,b| {erase(env,this,&b,a,z,true)?});
fn newline<'a>(env: &mut Env<'a>, this: &JObject<'a>) -> Result<bool> {
    let text = env.new_string("\n")?;
    Ok(forward!(
        env,
        this,
        "commitText",
        "(Ljava/lang/CharSequence;I)Z",
        V::Object(&text),
        V::Int(1)
    ))
}
edit!(send_key(event:JObject<'a>) |env,this,b| {
    let key=env.call_method(&event,js!("getKeyCode"),sig!("()I"),&[])?.i()?;
    let down=env.call_method(&event,js!("getAction"),sig!("()I"),&[])?.i()?==0;
    match key {
        67 => !down || erase(env,this,&b,1,0,false)?,
        66 => !down || newline(env,this)?,
        _ => forward!(env,this,"sendKeyEvent","(Landroid/view/KeyEvent;)Z",V::Object(&event)),
    }
});
edit!(action(code:i32) |env,this,b| {
    if code==6 {
        let _=forward!(env,this,"finishComposingText","()Z");
        b.text.lock().unwrap().done();
        true
    } else {newline(env,this)?}
});
