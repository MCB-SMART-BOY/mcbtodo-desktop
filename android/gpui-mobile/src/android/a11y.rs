// Accessibility for the framework NativeActivity. The APK supplies only two
// platform callback classes. AccessKit's low-level Android adapter owns the
// virtual tree, node IDs, hit testing, text navigation and action semantics.
// Build accesskit_android 0.7.5 with default features disabled.
use accesskit_android::{Adapter as AndroidAdapter, PlatformAction, QueuedEvents};
use gpui::{
    accesskit::{ActionHandler, ActionRequest, ActivationHandler, Affine, Rect, TreeUpdate},
    A11yCallbacks,
};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

#[cfg(all(target_os = "android", feature = "android-probe"))]
pub use platform::exercise;
#[cfg(target_os = "android")]
pub use platform::{attach, tick, Lifecycle};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}
static WINDOW: Mutex<Weak<Mutex<Engine>>> = Mutex::new(Weak::new());
static GEOMETRY: Mutex<Geometry> = Mutex::new(Geometry {
    size: None,
    offset: (0., 0.),
});
#[derive(Clone, Copy)]
struct Geometry {
    size: Option<(f64, f64)>,
    offset: (f64, f64),
}

pub(crate) fn set_root_size(width: f64, height: f64) {
    lock(&GEOMETRY).size = Some((width, height));
}

pub(crate) fn with_root_bounds(update: TreeUpdate) -> TreeUpdate {
    correct_bounds(update, *lock(&GEOMETRY))
}
fn correct_bounds(mut update: TreeUpdate, geometry: Geometry) -> TreeUpdate {
    let Some(root) = update.tree.as_ref().map(|t| t.root) else {
        return update;
    };
    let Some((_, node)) = update.nodes.iter_mut().find(|(id, _)| *id == root) else {
        return update;
    };
    if let (None, Some((width, height))) = (node.bounds(), geometry.size) {
        node.set_bounds(Rect::new(0., 0., width, height));
    }
    let (x, y) = geometry.offset;
    if x != 0. || y != 0. {
        // GPUI uses physical window coordinates. AccessKit adds the host's
        // screen location when publishing and hit-tests in local coordinates.
        let shift = Affine::translate((-x, -y));
        node.set_transform(node.transform().map_or(shift, |t| shift * *t));
    }
    update
}

// AccessKit 0.7.5 calls AccessibilityRecord.setScrollDeltaX/Y without
// checking SDK_INT. Android 8 supports absolute scroll positions only.
// Keep the original actions and bounds in the tree, intercept only scroll
// offsets on API 26/27, and send a host scroll event using the public API.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Position {
    x: Option<i32>,
    y: Option<i32>,
    max_x: Option<i32>,
    max_y: Option<i32>,
}
#[derive(Default)]
struct LegacyScroll {
    known: std::collections::HashMap<(gpui::accesskit::TreeId, gpui::accesskit::NodeId), Position>,
}
impl LegacyScroll {
    fn capture(&mut self, update: &mut TreeUpdate) -> Vec<Position> {
        let mut events = Vec::new();
        for (id, node) in &mut update.nodes {
            let key = (update.tree_id, *id);
            if node.scroll_x().is_none() && node.scroll_y().is_none() {
                self.known.remove(&key);
                continue;
            }
            let x = |value: f64| (value - node.scroll_x_min().unwrap_or(0.)) as i32;
            let y = |value: f64| (value - node.scroll_y_min().unwrap_or(0.)) as i32;
            let pos = Position {
                x: node.scroll_x().map(x),
                y: node.scroll_y().map(y),
                max_x: node.scroll_x_max().map(x),
                max_y: node.scroll_y_max().map(y),
            };
            node.clear_scroll_x();
            node.clear_scroll_y();
            if let Some(old) = self.known.insert(key, pos) {
                if !node.is_hidden()
                    && (old.x.zip(pos.x).is_some_and(|(a, b)| a != b)
                        || old.y.zip(pos.y).is_some_and(|(a, b)| a != b))
                {
                    events.push(pos);
                }
            }
        }
        events
    }
}
struct Activation {
    legacy: Option<LegacyScroll>,
    building: bool,
    callback: Box<dyn Fn() -> Option<TreeUpdate> + Send>,
}
impl ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.building = true;
        let mut update = with_root_bounds((self.callback)()?);
        if let Some(legacy) = &mut self.legacy {
            legacy.capture(&mut update);
        }
        Some(update)
    }
}
struct Actions(Box<dyn Fn(ActionRequest) + Send>);
impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        (self.0)(request)
    }
}

// One token per materialized provider. Reusing Android's virtual integer IDs
// in a new tree is safe only when old providers have already been invalidated.
#[derive(Debug)]
struct Token;
struct Engine {
    adapter: AndroidAdapter,
    activation: Activation,
    actions: Actions,
    deactivate: Box<dyn Fn() + Send>,
    bound: Option<Arc<Token>>,
}

impl Engine {
    fn new(callbacks: A11yCallbacks) -> Self {
        Self {
            adapter: AndroidAdapter::default(),
            activation: Activation {
                legacy: None,
                building: false,
                callback: callbacks.activation,
            },
            actions: Actions(callbacks.action),
            deactivate: callbacks.deactivation,
            bound: None,
        }
    }
    fn accepts(&self, token: &Arc<Token>) -> bool {
        self.bound
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(token, current))
    }
    fn reset(&mut self) {
        self.bound = None;
        self.activation.legacy = None;
        if std::mem::take(&mut self.activation.building) {
            (self.deactivate)();
        }
        self.adapter = AndroidAdapter::default();
    }
    fn bind(&mut self, token: Arc<Token>, sdk: i32) {
        self.reset();
        self.activation.legacy = (sdk < 28).then(LegacyScroll::default);
        self.bound = Some(token);
    }
    fn hover(&mut self, token: &Arc<Token>, action: i32, x: f32, y: f32) -> Option<QueuedEvents> {
        if !self.accepts(token) || !x.is_finite() || !y.is_finite() {
            return None;
        }
        self.adapter
            .on_hover_event(&mut self.activation, action, x, y)
    }
    fn perform(
        &mut self,
        token: &Arc<Token>,
        id: i32,
        action: &PlatformAction,
    ) -> Option<QueuedEvents> {
        if !self.accepts(token) {
            return None;
        }
        self.adapter.perform_action(&mut self.actions, id, action)
    }
}

pub struct Adapter(Arc<Mutex<Engine>>);
impl Adapter {
    pub(crate) fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
        let mut state = lock(&self.0);
        let Some(token) = state.bound.clone() else {
            return;
        };
        let Engine {
            adapter,
            activation,
            ..
        } = &mut *state;
        let mut scroll = Vec::new();
        let Some(events) = adapter.update_if_active(|| {
            let mut snapshot = update();
            if let Some(legacy) = &mut activation.legacy {
                scroll = legacy.capture(&mut snapshot);
            }
            snapshot
        }) else {
            return;
        };
        // Never hold the adapter lock while posting or raising events.
        drop(state);
        #[cfg(target_os = "android")]
        platform::enqueue(token, events, scroll);
        #[cfg(not(target_os = "android"))]
        drop((token, events, scroll));
    }
}
impl Drop for Adapter {
    fn drop(&mut self) {
        let mut current = lock(&WINDOW);
        if current.ptr_eq(&Arc::downgrade(&self.0)) {
            *current = Weak::new();
        }
        drop(current);
        lock(&self.0).reset();
        #[cfg(target_os = "android")]
        platform::refresh();
    }
}
pub(crate) fn install(callbacks: A11yCallbacks) -> Option<Adapter> {
    let window = Arc::new(Mutex::new(Engine::new(callbacks)));
    let previous = std::mem::replace(&mut *lock(&WINDOW), Arc::downgrade(&window));
    if let Some(old) = previous.upgrade() {
        lock(&old).reset();
    }
    #[cfg(target_os = "android")]
    platform::refresh();
    Some(Adapter(window))
}

#[cfg(target_os = "android")]
mod platform {
    use super::*;
    use accesskit_android::jni::{
        errors::Result,
        objects::{GlobalRef, JClass, JObject},
        sys::{jboolean, jint, jobject, JNI_FALSE, JNI_TRUE},
        JNIEnv, JavaVM, NativeMethod,
    };
    use android_activity::{AndroidApp, MainEvent};
    use std::{
        panic::{catch_unwind, AssertUnwindSafe},
        sync::{
            atomic::{AtomicBool, Ordering},
            OnceLock,
        },
        time::{Duration, Instant},
    };

    const DELEGATE: &str = "io.github.mcbsmartboy.mcbtodo.bridge.GpuiAccessibility";
    const PROVIDER: &str = "io.github.mcbsmartboy.mcbtodo.bridge.GpuiProvider";
    static CLASSES: OnceLock<Classes> = OnceLock::new();
    static ACTIVITY: Mutex<Weak<Session>> = Mutex::new(Weak::new());

    struct Classes {
        sdk: i32,
        delegate: GlobalRef,
        provider: GlobalRef,
    }
    struct Session {
        app: AndroidApp,
        classes: &'static Classes,
        visible: AtomicBool,
        scheduled: AtomicBool,
        last: Mutex<Option<Instant>>,
        binding: Mutex<Option<Arc<Binding>>>,
    }
    struct Binding {
        window: Weak<Mutex<Engine>>,
        token: Arc<Token>,
        host: GlobalRef,
        delegate: GlobalRef,
        provider: GlobalRef,
    }
    impl Binding {
        fn invalidate(&self) {
            if let Some(window) = self.window.upgrade() {
                let mut state = lock(&window);
                if state.accepts(&self.token) {
                    state.reset();
                }
            }
        }
        fn remove(&self, env: &mut JNIEnv) -> Result<()> {
            self.invalidate();
            let host = self.host.as_obj();
            env.call_method(
                host,
                "setAccessibilityDelegate",
                "(Landroid/view/View$AccessibilityDelegate;)V",
                &[(&JObject::null()).into()],
            )?;
            env.call_method(
                host,
                "setOnHoverListener",
                "(Landroid/view/View$OnHoverListener;)V",
                &[(&JObject::null()).into()],
            )?;
            let parent = env
                .call_method(host, "getParent", "()Landroid/view/ViewParent;", &[])?
                .l()?;
            if !parent.is_null() {
                env.call_method(
                    &parent,
                    "removeView",
                    "(Landroid/view/View;)V",
                    &[host.into()],
                )?;
            }
            Ok(())
        }
        fn update_offset(&self, env: &mut JNIEnv) -> Result<()> {
            let xy = env.new_int_array(2)?;
            env.call_method(
                self.host.as_obj(),
                "getLocationInWindow",
                "([I)V",
                &[(&xy).into()],
            )?;
            let mut point = [0; 2];
            env.get_int_array_region(&xy, 0, &mut point)?;
            let offset = (f64::from(point[0]), f64::from(point[1]));
            let mut geometry = lock(&GEOMETRY);
            if geometry.offset != offset {
                geometry.offset = offset;
                drop(geometry);
                crate::mark_text_input_dirty();
            }
            Ok(())
        }
    }

    // These are public platform overrides on classes packaged in the APK.
    // NativeActivity does not promise to invoke JNI_OnLoad for its app library.
    fn register(env: &mut JNIEnv, activity: &JObject) -> Result<Classes> {
        let loader = env
            .call_method(activity, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
            .l()?;
        let mut load = |name: &str, methods: &[NativeMethod]| -> Result<GlobalRef> {
            let name = env.new_string(name)?;
            let class = env
                .call_method(
                    &loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[(&name).into()],
                )?
                .l()?;
            let class = JClass::from(class);
            env.register_native_methods(&class, methods)?;
            env.new_global_ref(&class)
        };
        macro_rules! method {
            ($fn:ident,$name:literal,$sig:literal) => {
                NativeMethod {
                    name: $name.into(),
                    sig: $sig.into(),
                    fn_ptr: $fn as *mut std::ffi::c_void,
                }
            };
        }
        let delegate = load(
            DELEGATE,
            &[
                method!(
                    provider,
                    "getAccessibilityNodeProvider",
                    "(Landroid/view/View;)Landroid/view/accessibility/AccessibilityNodeProvider;"
                ),
                method!(
                    hover,
                    "onHover",
                    "(Landroid/view/View;Landroid/view/MotionEvent;)Z"
                ),
            ],
        )?;
        let provider = load(
            PROVIDER,
            &[
                method!(
                    create_info,
                    "createAccessibilityNodeInfo",
                    "(I)Landroid/view/accessibility/AccessibilityNodeInfo;"
                ),
                method!(
                    find_focus,
                    "findFocus",
                    "(I)Landroid/view/accessibility/AccessibilityNodeInfo;"
                ),
                method!(perform_action, "performAction", "(IILandroid/os/Bundle;)Z"),
            ],
        )?;
        let sdk = env
            .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()?;
        Ok(Classes {
            delegate,
            provider,
            sdk,
        })
    }
    fn with_activity<T>(
        app: &AndroidApp,
        f: impl FnOnce(&mut JNIEnv, &JObject) -> Result<T>,
    ) -> std::result::Result<T, String> {
        // SAFETY: AndroidApp keeps the VM pointer valid for this borrow.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.map_err(|e| e.to_string())?;
        let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
        let raw = app.activity_as_ptr() as jobject;
        // SAFETY: jni 0.21 JObject is repr(transparent) over jobject.
        // AndroidApp owns this global. Borrow it, never construct a local
        // owner from it or retain a reference outside this call.
        let activity = unsafe { &*std::ptr::addr_of!(raw).cast::<JObject<'_>>() };
        let result = catch_unwind(AssertUnwindSafe(|| {
            env.with_local_frame(128, |env| f(env, activity))
        }));
        match result {
            Ok(Ok(value)) => Ok(value),
            other => {
                let _ = env.exception_clear();
                match other {
                    Ok(Err(e)) => Err(e.to_string()),
                    _ => Err("accessibility framework call failed".to_string()),
                }
            }
        }
    }
    #[must_use]
    pub struct Lifecycle(Arc<Session>);
    pub fn attach(app: &AndroidApp) -> std::result::Result<Lifecycle, String> {
        if CLASSES.get().is_none() {
            let classes = with_activity(app, register)?;
            let _ = CLASSES.set(classes);
        }
        let session = Arc::new(Session {
            app: app.clone(),
            classes: CLASSES
                .get()
                .ok_or("unregistered accessibility callbacks")?,
            visible: AtomicBool::new(true),
            scheduled: AtomicBool::new(false),
            last: Mutex::new(None),
            binding: Mutex::new(None),
        });
        let old = std::mem::replace(&mut *lock(&ACTIVITY), Arc::downgrade(&session));
        if let Some(old) = old.upgrade() {
            old.stop();
        }
        refresh();
        Ok(Lifecycle(session))
    }
    impl Lifecycle {
        pub fn event(&self, event: &MainEvent<'_>) {
            match event {
                MainEvent::Start | MainEvent::Resume { .. } => {
                    self.0.visible.store(true, Ordering::Release)
                }
                MainEvent::Stop => self.0.stop(),
                MainEvent::Destroy => {
                    self.detach();
                    return;
                }
                MainEvent::InitWindow { .. }
                | MainEvent::WindowResized { .. }
                | MainEvent::ContentRectChanged { .. }
                | MainEvent::ConfigChanged { .. }
                | MainEvent::GainedFocus => {}
                _ => return,
            }
            refresh();
        }
        fn detach(&self) {
            let mut current = lock(&ACTIVITY);
            if current.ptr_eq(&Arc::downgrade(&self.0)) {
                *current = Weak::new();
            }
            drop(current);
            self.0.stop();
        }
    }
    impl Drop for Lifecycle {
        fn drop(&mut self) {
            self.detach();
        }
    }

    fn session() -> Option<Arc<Session>> {
        lock(&ACTIVITY).upgrade()
    }
    pub fn tick() {
        if let Some(s) = session() {
            s.schedule(false);
        }
    }
    pub(super) fn refresh() {
        if let Some(s) = session() {
            s.schedule(true);
        }
    }
    impl Session {
        fn stop(&self) {
            self.visible.store(false, Ordering::Release);
            let binding = lock(&self.binding).clone();
            if let Some(binding) = binding {
                binding.invalidate();
            }
        }
        fn schedule(self: &Arc<Self>, force: bool) {
            if !force
                && (!self.visible.load(Ordering::Acquire)
                    || lock(&self.last)
                        .is_some_and(|last| last.elapsed() < Duration::from_millis(200)))
            {
                return;
            }
            if self.scheduled.swap(true, Ordering::AcqRel) {
                return;
            }
            let weak = Arc::downgrade(self);
            self.app.run_on_java_main_thread(Box::new(move || {
                let Some(s) = weak.upgrade() else { return };
                s.scheduled.store(false, Ordering::Release);
                if !lock(&ACTIVITY).ptr_eq(&weak) {
                    return;
                }
                *lock(&s.last) = Some(Instant::now());
                if let Err(error) = with_activity(&s.app, |env, activity| s.sync(env, activity)) {
                    log::error!("Cannot refresh accessibility host: {error}");
                }
            }));
        }
        fn sync(&self, env: &mut JNIEnv, activity: &JObject) -> Result<()> {
            let window = lock(&WINDOW)
                .upgrade()
                .filter(|_| self.visible.load(Ordering::Acquire));
            let old = lock(&self.binding).clone();
            if let Some(binding) = old {
                if let Some(window) = &window {
                    if binding.window.ptr_eq(&Arc::downgrade(window)) {
                        // A client may disconnect between consecutive tree queries.
                        // Keep its virtual ID map for this visible window and
                        // retire it only on actual host/window replacement.
                        if lock(window).accepts(&binding.token) {
                            return binding.update_offset(env);
                        }
                    }
                }
                *lock(&self.binding) = None;
                binding.remove(env)?;
            }
            let Some(window) = window else { return Ok(()) };
            if env.call_method(activity, "isDestroyed", "()Z", &[])?.z()?
                || env.call_method(activity, "isFinishing", "()Z", &[])?.z()?
            {
                return Ok(());
            }
            let host = env.new_object(
                "android/view/View",
                "(Landroid/content/Context;)V",
                &[activity.into()],
            )?;
            env.call_method(&host, "setImportantForAccessibility", "(I)V", &[1.into()])?;
            env.call_method(&host, "setFocusable", "(Z)V", &[JNI_FALSE.into()])?;
            env.call_method(&host, "setClickable", "(Z)V", &[JNI_FALSE.into()])?;
            env.call_method(&host, "setSaveEnabled", "(Z)V", &[JNI_FALSE.into()])?;
            let dc: &JClass = self.classes.delegate.as_obj().into();
            let pc: &JClass = self.classes.provider.as_obj().into();
            let delegate = env.new_object(dc, "()V", &[])?;
            let provider = env.new_object(pc, "()V", &[])?;
            env.call_method(
                &host,
                "setAccessibilityDelegate",
                "(Landroid/view/View$AccessibilityDelegate;)V",
                &[(&delegate).into()],
            )?;
            env.call_method(
                &host,
                "setOnHoverListener",
                "(Landroid/view/View$OnHoverListener;)V",
                &[(&delegate).into()],
            )?;
            let params = env.new_object(
                "android/view/ViewGroup$LayoutParams",
                "(II)V",
                &[(-1).into(), (-1).into()],
            )?;
            let binding = Arc::new(Binding {
                token: Arc::new(Token),
                window: Arc::downgrade(&window),
                delegate: env.new_global_ref(&delegate)?,
                provider: env.new_global_ref(&provider)?,
                host: env.new_global_ref(&host)?,
            });
            {
                let mut state = lock(&window);
                if !lock(&WINDOW).ptr_eq(&binding.window) || !self.visible.load(Ordering::Acquire) {
                    return Ok(());
                }
                state.bind(binding.token.clone(), self.classes.sdk);
            }
            *lock(&self.binding) = Some(binding.clone());
            if let Err(error) = env.call_method(
                activity,
                "addContentView",
                "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
                &[(&host).into(), (&params).into()],
            ) {
                *lock(&self.binding) = None;
                binding.invalidate();
                return Err(error);
            }
            binding.update_offset(env)
        }
    }
    fn enabled(env: &mut JNIEnv, activity: &JObject) -> Result<bool> {
        let service = env.new_string("accessibility")?;
        let manager = env
            .call_method(
                activity,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[(&service).into()],
            )?
            .l()?;
        env.call_method(&manager, "isEnabled", "()Z", &[])?.z()
    }

    fn current() -> Option<Arc<Binding>> {
        let s = session()?;
        if !s.visible.load(Ordering::Acquire) {
            return None;
        }
        let binding = lock(&s.binding).clone()?;
        if !lock(&WINDOW).ptr_eq(&binding.window) {
            return None;
        }
        Some(binding)
    }

    fn legacy_scroll(env: &mut JNIEnv, host: &JObject, pos: Position) -> Result<()> {
        const TYPE_VIEW_SCROLLED: jint = 4096;
        let event = env
            .call_static_method(
                "android/view/accessibility/AccessibilityEvent",
                "obtain",
                "(I)Landroid/view/accessibility/AccessibilityEvent;",
                &[TYPE_VIEW_SCROLLED.into()],
            )?
            .l()?;
        env.call_method(
            host,
            "onInitializeAccessibilityEvent",
            "(Landroid/view/accessibility/AccessibilityEvent;)V",
            &[(&event).into()],
        )?;
        env.call_method(
            &event,
            "setSource",
            "(Landroid/view/View;)V",
            &[host.into()],
        )?;
        env.call_method(&event, "setScrollable", "(Z)V", &[JNI_TRUE.into()])?;
        for (method, value) in [
            ("setScrollX", pos.x),
            ("setScrollY", pos.y),
            ("setMaxScrollX", pos.max_x),
            ("setMaxScrollY", pos.max_y),
        ] {
            if let Some(value) = value {
                env.call_method(&event, method, "(I)V", &[value.into()])?;
            }
        }
        let parent = env
            .call_method(host, "getParent", "()Landroid/view/ViewParent;", &[])?
            .l()?;
        if !parent.is_null() {
            env.call_method(
                &parent,
                "requestSendAccessibilityEvent",
                "(Landroid/view/View;Landroid/view/accessibility/AccessibilityEvent;)Z",
                &[host.into(), (&event).into()],
            )?;
        }
        Ok(())
    }
    fn raise(
        env: &mut JNIEnv,
        binding: &Binding,
        events: QueuedEvents,
        scroll: Vec<Position>,
    ) -> Result<()> {
        if current().is_some_and(|b| Arc::ptr_eq(&binding.token, &b.token))
            && env
                .call_method(binding.host.as_obj(), "isAttachedToWindow", "()Z", &[])?
                .z()?
        {
            // AccessKit 0.7.5 sends to ViewParent directly. Android throws
            // when the last service disconnects (e.g. after a tree dump).
            // Check on the UI looper at delivery time, not when we queued it.
            // The action itself has already been delivered to the workbench.
            let context = env
                .call_method(
                    binding.host.as_obj(),
                    "getContext",
                    "()Landroid/content/Context;",
                    &[],
                )?
                .l()?;
            if !enabled(env, &context)? {
                return Ok(());
            }
            events.raise(env, binding.host.as_obj());
            for position in scroll {
                env.with_local_frame(8, |env| legacy_scroll(env, binding.host.as_obj(), position))?;
            }
        }
        Ok(())
    }
    pub(super) fn enqueue(token: Arc<Token>, events: QueuedEvents, scroll: Vec<Position>) {
        let Some(s) = session() else { return };
        let weak = Arc::downgrade(&s);
        s.app.run_on_java_main_thread(Box::new(move || {
            let Some(s) = weak.upgrade() else { return };
            let Some(binding) = current() else { return };
            if !Arc::ptr_eq(&binding.token, &token) {
                return;
            }
            if let Err(error) = with_activity(&s.app, |env, _| raise(env, &binding, events, scroll))
            {
                log::warn!("Cannot send accessibility update: {error}");
            }
        }));
    }

    // No panic or pending exception from a failed framework call may escape
    // the JNI boundary. All references returned to ART are local references.
    fn callback<'local, T: Default>(
        mut env: JNIEnv<'local>,
        operation: impl FnOnce(&mut JNIEnv<'local>, Arc<Binding>) -> Result<T>,
    ) -> T {
        let result = catch_unwind(AssertUnwindSafe(|| match current() {
            Some(binding) => operation(&mut env, binding),
            None => Ok(T::default()),
        }));
        match result {
            Ok(Ok(value)) => value,
            _ => {
                let _ = env.exception_clear();
                log::warn!("Accessibility callback unavailable");
                T::default()
            }
        }
    }
    extern "system" fn provider(env: JNIEnv, this: JObject, host: JObject) -> jobject {
        callback(env, |env, b| {
            if !env.is_same_object(&this, b.delegate.as_obj())?
                || !env.is_same_object(&host, b.host.as_obj())?
            {
                return Ok(std::ptr::null_mut());
            }
            Ok(env.new_local_ref(b.provider.as_obj())?.into_raw())
        })
    }
    extern "system" fn hover(
        env: JNIEnv,
        this: JObject,
        host: JObject,
        motion: JObject,
    ) -> jboolean {
        callback(env, |env, b| {
            if !env.is_same_object(&this, b.delegate.as_obj())?
                || !env.is_same_object(&host, b.host.as_obj())?
                || motion.is_null()
            {
                return Ok(JNI_FALSE);
            }
            let Some(window) = b.window.upgrade() else {
                return Ok(JNI_FALSE);
            };
            let context = env
                .call_method(&host, "getContext", "()Landroid/content/Context;", &[])?
                .l()?;
            if !enabled(env, &context)? {
                return Ok(JNI_FALSE);
            }
            b.update_offset(env)?;
            let action = env
                .call_method(&motion, "getActionMasked", "()I", &[])?
                .i()?;
            let x = env.call_method(&motion, "getX", "()F", &[])?.f()?;
            let y = env.call_method(&motion, "getY", "()F", &[])?.f()?;
            let events = lock(&window).hover(&b.token, action, x, y);
            let Some(events) = events else {
                return Ok(JNI_FALSE);
            };
            raise(env, &b, events, Vec::new())?;
            Ok(JNI_TRUE)
        })
    }
    fn info<'local>(
        env: &mut JNIEnv<'local>,
        binding: &Binding,
        this: &JObject,
        id: jint,
        focus: bool,
    ) -> Result<JObject<'local>> {
        if !env.is_same_object(this, binding.provider.as_obj())? {
            return Ok(JObject::null());
        }
        let Some(window) = binding.window.upgrade() else {
            return Ok(JObject::null());
        };
        binding.update_offset(env)?;
        let mut state = lock(&window);
        if !state.accepts(&binding.token) {
            return Ok(JObject::null());
        }
        let Engine {
            adapter,
            activation,
            ..
        } = &mut *state;
        let host = binding.host.as_obj();
        let node = if focus {
            adapter.find_focus(activation, env, host, id)
        } else {
            adapter.create_accessibility_node_info(activation, env, host, id)
        };
        drop(state);
        if !node.is_null() {
            // AccessKit advertises ACTION_CLICK but does not populate the
            // independent clickable property read by Android services.
            let actions = env.call_method(&node, "getActions", "()I", &[])?.i()?;
            let enabled = env.call_method(&node, "isEnabled", "()Z", &[])?.z()?;
            if supported(16, actions, enabled) {
                env.call_method(&node, "setClickable", "(Z)V", &[JNI_TRUE.into()])?;
                if CLASSES.get().is_some_and(|c| c.sdk >= 28) {
                    env.call_method(
                        &node,
                        "setScreenReaderFocusable",
                        "(Z)V",
                        &[JNI_TRUE.into()],
                    )?;
                }
            }
        }
        Ok(node)
    }
    // Only the synthetic application enables this entry. Exercise the real
    // generated provider, including registration and Android's virtual ids.
    #[cfg(feature = "android-probe")]
    pub fn exercise(click: bool) {
        let Some(session) = session() else { return };
        let app = session.app.clone();
        app.run_on_java_main_thread(Box::new(move||{
            let Some(binding)=current() else{return};
            let result=with_activity(&session.app,|env,_|{
                let provider=binding.provider.as_obj();
                for id in -1i32..512 {
                    let month=env.with_local_frame(24,|env|->Result<bool>{
                        let node=env.call_method(provider,"createAccessibilityNodeInfo","(I)Landroid/view/accessibility/AccessibilityNodeInfo;",&[id.into()])?.l()?;
                        if node.is_null(){return Ok(false)}
                        let label=env.call_method(&node,"getContentDescription","()Ljava/lang/CharSequence;",&[])?.l()?;
                        let label=if label.is_null(){String::new()}else{
                            let text=env.call_method(&label,"toString","()Ljava/lang/String;",&[])?.l()?;
                            let s=accesskit_android::jni::objects::JString::from(text);
                            let value:String=env.get_string(&s)?.into();
                            value
                        };
                        let actions=env.call_method(&node,"getActions","()I",&[])?.i()?;
                        let clickable=env.call_method(&node,"isClickable","()Z",&[])?.z()?;
                        if matches!(label.as_str(),"月"|"周"|"新建第一项工作") {
                            log::info!("probe provider id={id} label={label} actions={actions:#x} clickable={clickable}");
                        }
                        env.call_method(&node,"recycle","()V",&[])?;
                        Ok(label=="月" && clickable)
                    })?;
                    if month && click {
                        let accepted=env.call_method(provider,"performAction","(IILandroid/os/Bundle;)Z",&[id.into(),16i32.into(),(&JObject::null()).into()])?.z()?;
                        log::info!("probe provider ACTION_CLICK accepted={accepted}");
                        break;
                    }
                }
                Ok(())
            });
            if result.is_err(){log::warn!("provider probe failed");}
        }));
    }

    extern "system" fn create_info(env: JNIEnv, this: JObject, id: jint) -> jobject {
        callback(
            env,
            |env, b| Ok(info(env, &b, &this, id, false)?.into_raw()),
        )
    }
    extern "system" fn find_focus(env: JNIEnv, this: JObject, focus_type: jint) -> jobject {
        callback(env, |env, b| {
            Ok(info(env, &b, &this, focus_type, true)?.into_raw())
        })
    }
    extern "system" fn perform_action(
        env: JNIEnv,
        this: JObject,
        id: jint,
        action: jint,
        bundle: JObject,
    ) -> jboolean {
        callback(env, |env, b| {
            // Reject stale IDs, unsupported actions and clicks on disabled
            // controls. Accessibility focus can still visit a disabled node.
            let node = info(env, &b, &this, id, false)?;
            if node.is_null() {
                return Ok(JNI_FALSE);
            }
            let advertised = env.call_method(&node, "getActions", "()I", &[])?.i()?;
            let enabled = env.call_method(&node, "isEnabled", "()Z", &[])?.z()?;
            env.call_method(&node, "recycle", "()V", &[])?;
            if !supported(action, advertised, enabled) {
                return Ok(JNI_FALSE);
            }
            let Some(action) = PlatformAction::from_java(env, action, &bundle) else {
                return Ok(JNI_FALSE);
            };
            let Some(window) = b.window.upgrade() else {
                return Ok(JNI_FALSE);
            };
            let events = lock(&window).perform(&b.token, id, &action);
            let Some(events) = events else {
                return Ok(JNI_FALSE);
            };
            raise(env, &b, events, Vec::new())?;
            Ok(JNI_TRUE)
        })
    }
}

fn supported(action: i32, advertised: i32, enabled: bool) -> bool {
    const FOCUS_ACCESSIBILITY: i32 = 64;
    const CLEAR_ACCESSIBILITY_FOCUS: i32 = 128;
    action > 0
        && action.count_ones() == 1
        && advertised & action != 0
        && (enabled || matches!(action, FOCUS_ACCESSIBILITY | CLEAR_ACCESSIBILITY_FOCUS))
}
