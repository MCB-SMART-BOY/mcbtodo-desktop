use super::*;
use accesskit::{
    Action, ActionData, Node, NodeId as Id, Orientation, Role, ScrollUnit, TextPosition,
    TextSelection, Tree, TreeId,
};
use accesskit_android::jni::{self, objects::JObject};
use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::atomic::{AtomicUsize, Ordering},
};
const ITEM: Id = Id(u64::MAX - 17);
fn make(role: Role, actions: &[Action]) -> TreeUpdate {
    let mut root = Node::new(Role::Window);
    root.set_children([ITEM]);
    root.set_bounds(Rect::new(0., 0., 300., 200.));
    let mut item = Node::new(role);
    item.set_bounds(Rect::new(25., 10., 190., 150.));
    item.set_label("合成节点");
    for action in actions {
        item.add_action(*action);
    }
    TreeUpdate {
        nodes: vec![(Id(1), root), (ITEM, item)],
        tree: Some(Tree::new(Id(1))),
        tree_id: TreeId::ROOT,
        focus: Id(1),
    }
}

#[derive(Default)]
struct Seen {
    activations: AtomicUsize,
    deactivations: AtomicUsize,
    requests: Mutex<Vec<ActionRequest>>,
}
fn configured(tree: TreeUpdate) -> (Engine, Arc<Token>, Arc<Seen>) {
    let seen = Arc::new(Seen::default());
    let (start, action, end) = (seen.clone(), seen.clone(), seen.clone());
    let mut state = Engine::new(A11yCallbacks {
        activation: Box::new(move || {
            start.activations.fetch_add(1, Ordering::SeqCst);
            Some(tree.clone())
        }),
        action: Box::new(move |request| lock(&action.requests).push(request)),
        deactivation: Box::new(move || {
            end.deactivations.fetch_add(1, Ordering::SeqCst);
        }),
    });
    let token = Arc::new(Token);
    state.bind(token.clone(), 37);
    (state, token, seen)
}
#[test]
fn bounds_fill_and_transform_only_the_root() {
    let mut tree = make(Role::Button, &[Action::Click]);
    tree.nodes[0].1.clear_bounds();
    tree.nodes[0].1.set_transform(Affine::scale(2.));
    let geometry = Geometry {
        size: Some((720., 1280.)),
        offset: (7., 30.),
    };
    let result = correct_bounds(tree, geometry);
    assert_eq!(
        result.nodes[0].1.bounds(),
        Some(Rect::new(0., 0., 720., 1280.))
    );
    assert_eq!(
        result.nodes[0].1.transform(),
        Some(&(Affine::translate((-7., -30.)) * Affine::scale(2.)))
    );
    assert!(result.nodes[1].1.transform().is_none());
}
#[test]
fn incremental_patch_does_not_reapply_root_transform() {
    let mut tree = make(Role::Button, &[Action::Click]);
    tree.tree = None;
    tree.nodes.remove(0);
    let previous = tree.nodes[0].1.bounds();
    let result = correct_bounds(
        tree,
        Geometry {
            size: Some((20., 20.)),
            offset: (0., 50.),
        },
    );
    assert_eq!(result.nodes[0].1.bounds(), previous);
    assert!(result.nodes[0].1.transform().is_none());
}
#[test]
fn hover_activation_is_lazy_and_rebinding_retires_the_old_provider() {
    let (mut state, token, seen) = configured(make(Role::Button, &[Action::Click]));
    assert!(state
        .adapter
        .update_if_active(|| panic!("inactive producer"))
        .is_none());
    assert!(state.hover(&token, 0, 50., 50.).is_none());
    assert!(state.hover(&token, 9, f32::NAN, 50.).is_none());
    assert_eq!(seen.activations.load(Ordering::SeqCst), 0);
    for action in [9, 7, 7, 10] {
        assert!(state.hover(&token, action, 50., 50.).is_some());
    }
    assert_eq!(seen.activations.load(Ordering::SeqCst), 1);
    let replacement = Arc::new(Token);
    state.bind(replacement.clone(), 37);
    assert_eq!(seen.deactivations.load(Ordering::SeqCst), 1);
    assert!(state.hover(&token, 9, 50., 50.).is_none());
    assert!(state.hover(&replacement, 9, 50., 50.).is_some());
    assert_eq!(seen.activations.load(Ordering::SeqCst), 2);
    state.reset();
    state.reset();
    assert_eq!(seen.deactivations.load(Ordering::SeqCst), 2);
}
#[test]
fn rejects_unadvertised_composite_and_disabled_edits() {
    assert!(!supported(0, 0, true));
    assert!(!supported(17, 17, true));
    assert!(!supported(16, 1, true));
    assert!(!supported(16, 17, false));
    assert!(supported(64, 64, false));
    assert!(supported(128, 128, false));
    assert!(supported(1 << 17, 1 << 17, true));
}

// Use the host JDK's public JNI Invocation API, without compiling any JVM
// classes. Only Android Bundle-free paths run here. A real UI thread and
// Android framework are required for node creation and event delivery.
fn host_vm() -> jni::JavaVM {
    use jni::sys::*;
    type Start = unsafe extern "system" fn(*mut *mut JavaVM, *mut *mut c_void, *mut c_void) -> i32;
    let home = std::env::var_os("JAVA_HOME").expect("set JAVA_HOME to the host JDK");
    let file = std::path::PathBuf::from(home).join("lib/server/libjvm.so");
    let mut flags = [c"-Xcheck:jni", c"-XX:-UsePerfData"].map(|s| JavaVMOption {
        optionString: s.as_ptr().cast_mut(),
        extraInfo: null_mut(),
    });
    let mut args = JavaVMInitArgs {
        version: JNI_VERSION_1_8,
        nOptions: flags.len() as i32,
        options: flags.as_mut_ptr(),
        ignoreUnrecognized: JNI_FALSE,
    };
    let mut vm = null_mut();
    let mut env = null_mut();
    // SAFETY: one invocation in this test process, standard ABI, JVM mapped
    // until process exit. JNI validates the options and returns the VM pointer.
    unsafe {
        let library = Box::leak(Box::new(libloading::Library::new(file).unwrap()));
        let start: libloading::Symbol<Start> = library.get(b"JNI_CreateJavaVM").unwrap();
        assert_eq!(
            start(&mut vm, &mut env, std::ptr::from_mut(&mut args).cast()),
            JNI_OK
        );
        jni::JavaVM::from_raw(vm).unwrap()
    }
}
#[test]
#[ignore = "optional host VM check via cargo xtask test-accessibility"]
fn jni_platform_actions_click_focus_scroll_text_selection_and_stale_targets() {
    let vm = host_vm();
    let mut env = vm.attach_current_thread().unwrap();
    let mut action = |id| PlatformAction::from_java(&mut env, id, &JObject::null()).unwrap();
    let click = action(16);
    let focus = action(1);
    let a11y_focus = action(64);
    let clear_focus = action(128);
    let backward = action(1 << 13);
    let forward = action(1 << 12);
    let collapse = action(1 << 17);
    let (mut state, token, seen) = configured(make(Role::Button, &[Action::Click, Action::Focus]));
    assert!(state.hover(&token, 9, 35., 50.).is_some());
    // AccessKit assigns a per-provider ID on hit test; ID 0 is the first
    // virtual child. The API returns -1 for the host node itself.
    assert!(state.perform(&token, 0, &a11y_focus).is_some());
    assert!(state.perform(&token, 0, &clear_focus).is_some());
    assert!(lock(&seen.requests).is_empty());
    for a in [&click, &focus] {
        assert!(state.perform(&token, 0, a).is_some());
    }
    let requests = lock(&seen.requests).clone();
    assert_eq!(requests[0].action, Action::Click);
    assert_eq!(requests[1].action, Action::Focus);
    assert!(requests
        .iter()
        .all(|r| r.target_node == ITEM && r.target_tree == TreeId::ROOT));
    let mut root = Node::new(Role::Window);
    root.set_bounds(Rect::new(0., 0., 300., 200.));
    let removed = TreeUpdate {
        nodes: vec![(Id(1), root)],
        tree: None,
        tree_id: TreeId::ROOT,
        focus: Id(1),
    };
    assert!(state.adapter.update_if_active(|| removed).is_some());
    assert!(state.perform(&token, 0, &click).is_none());
    let replacement = Arc::new(Token);
    state.bind(replacement.clone(), 37);
    state.hover(&replacement, 9, 35., 50.);
    assert!(state.perform(&token, 0, &click).is_none());
    assert_eq!(lock(&seen.requests).len(), 2);

    for (orientation, up, down) in [
        (Orientation::Vertical, Action::ScrollUp, Action::ScrollDown),
        (
            Orientation::Horizontal,
            Action::ScrollLeft,
            Action::ScrollRight,
        ),
    ] {
        let mut update = make(Role::ScrollView, &[up, down]);
        update.nodes[1].1.set_orientation(orientation);
        let (mut state, token, seen) = configured(update);
        state.hover(&token, 9, 35., 50.);
        assert!(state.perform(&token, 0, &backward).is_some());
        assert!(state.perform(&token, 0, &forward).is_some());
        let received = lock(&seen.requests);
        assert_eq!((received[0].action, received[1].action), (up, down));
        assert!(received.iter().all(|r| r.target_node == ITEM
            && matches!(r.data, Some(ActionData::ScrollUnit(ScrollUnit::Page)))));
    }

    let mut input = make(Role::TextInput, &[Action::SetTextSelection]);
    let caret = TextPosition {
        node: Id(3),
        character_index: 2,
    };
    input.focus = ITEM;
    input.nodes[1].1.set_children([Id(3)]);
    input.nodes[1].1.set_text_selection(TextSelection {
        anchor: TextPosition {
            node: Id(3),
            character_index: 0,
        },
        focus: caret,
    });
    let mut run = Node::new(Role::TextRun);
    run.set_value("文🌻");
    run.set_character_lengths([3, 4]);
    run.set_word_starts([0, 1]);
    input.nodes.push((Id(3), run));
    let (mut state, token, seen) = configured(input);
    assert!(state.hover(&token, 9, 35., 50.).is_some());
    assert!(state.perform(&token, 0, &collapse).is_some());
    let received = lock(&seen.requests);
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].target_node, ITEM);
    assert_eq!(received[0].action, Action::SetTextSelection);
    let Some(ActionData::SetTextSelection(selection)) = &received[0].data else {
        panic!("expected text selection")
    };
    assert_eq!((selection.anchor, selection.focus), (caret, caret));
}

#[test]
fn android_eight_uses_absolute_events_without_unavailable_delta_methods() {
    let mut first = make(Role::ScrollView, &[Action::ScrollDown, Action::ScrollUp]);
    let node = &mut first.nodes[1].1;
    node.set_scroll_y_min(-10.);
    node.set_scroll_y(5.);
    node.set_scroll_y_max(300.);
    let mut old = LegacyScroll::default();
    let mut second = first.clone();
    assert!(old.capture(&mut first).is_empty());
    assert!(first.nodes[1].1.scroll_y().is_none());
    assert!(first.nodes[1].1.supports_action(Action::ScrollDown));
    second.nodes[1].1.set_scroll_y(25.);
    let events = old.capture(&mut second);
    assert_eq!(
        events,
        vec![Position {
            x: None,
            y: Some(35),
            max_x: None,
            max_y: Some(310)
        }]
    );
    assert_eq!(first.nodes[1].1.bounds(), second.nodes[1].1.bounds());
    assert!(second.nodes[1].1.scroll_y().is_none());
    let (mut state, token, _) = configured(second);
    for api in [26, 27, 28, 33, 37] {
        state.bind(token.clone(), api);
        assert_eq!(state.activation.legacy.is_some(), api < 28);
    }
}
