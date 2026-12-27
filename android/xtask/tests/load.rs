//! Static counterpart to the former loader's reflection checks. Only ART on
//! Android can actually load NativeActivity and register these native methods.
//! Decode the generated in-memory test artifact independently of its emitter.
use platform_dex::{Callback::*, generate};
use std::collections::BTreeSet;

struct Dex(Vec<u8>);
impl Dex {
    fn word(&self, p: usize) -> usize {
        u32::from_le_bytes(self.0[p..p + 4].try_into().unwrap()) as usize
    }
    fn half(&self, p: usize) -> usize {
        u16::from_le_bytes(self.0[p..p + 2].try_into().unwrap()) as usize
    }
    fn next(&self, p: &mut usize) -> usize {
        let mut value = 0;
        for shift in (0..35).step_by(7) {
            let byte = self.0[*p];
            *p += 1;
            value |= usize::from(byte & 127) << shift;
            if byte < 128 {
                return value;
            }
        }
        panic!("invalid ULEB128")
    }
    fn string(&self, i: usize) -> &str {
        let mut at = self.word(self.word(60) + i * 4);
        let n = self.next(&mut at);
        // All class and method descriptors in this bridge are ASCII.
        assert_eq!(self.0[at + n], 0);
        std::str::from_utf8(&self.0[at..at + n]).unwrap()
    }
    fn ty(&self, i: usize) -> &str {
        self.string(self.word(self.word(68) + 4 * i))
    }
    fn types(&self, at: usize) -> String {
        if at == 0 {
            return String::new();
        }
        (0..self.word(at))
            .map(|i| self.ty(self.half(at + 4 + 2 * i)))
            .collect()
    }
    fn method(&self, owner: &str, id: usize) -> String {
        let method = self.word(92) + id * 8;
        assert_eq!(self.ty(self.half(method)), owner);
        let name = self.string(self.word(method + 4));
        let proto = self.word(76) + self.half(method + 2) * 12;
        let args = self.types(self.word(proto + 8));
        let result = self.ty(self.word(proto + 4));
        format!("{name}({args}){result}")
    }
    fn check(&self, owner: &str, parent: &str, interfaces: &str, methods: &[&str]) {
        let class = (0..self.word(96))
            .map(|i| self.word(100) + 32 * i)
            .find(|&p| self.ty(self.word(p)) == owner)
            .expect("missing platform subclass");
        assert_eq!(self.ty(self.word(class + 8)), parent);
        assert_eq!(self.types(self.word(class + 12)), interfaces);
        let mut p = self.word(class + 24);
        assert_eq!(self.next(&mut p), 0);
        assert_eq!(self.next(&mut p), 0);
        assert_eq!(self.next(&mut p), 1);
        assert_eq!(self.next(&mut p), methods.len());
        let constructor = match parent {
            "Landroid/widget/EditText;" => "<init>(Landroid/content/Context;)V",
            "Landroid/view/inputmethod/InputConnectionWrapper;" => {
                "<init>(Landroid/view/inputmethod/InputConnection;Z)V"
            }
            _ => "<init>()V",
        };
        assert_eq!(self.method(owner, self.next(&mut p)), constructor);
        assert_eq!(self.next(&mut p), 0x10001);
        let code = self.next(&mut p);
        assert_ne!(code, 0);
        assert_eq!(self.word(code + 12), 4);
        assert_eq!(self.half(code + 16) & 0xff, 0x70); // invoke-direct
        assert_eq!(self.method(parent, self.half(code + 18)), constructor);
        assert_eq!(self.half(code + 22), 0x0e); // return-void
        let mut index = 0;
        let mut signatures = BTreeSet::new();
        for _ in methods {
            index += self.next(&mut p);
            let method = self.method(owner, index);
            let access = if method.starts_with("onActivityResult(") {
                0x104
            } else {
                0x101
            };
            assert_eq!(self.next(&mut p), access);
            assert_eq!(self.next(&mut p), 0);
            assert!(signatures.insert(method));
        }
        for signature in methods {
            assert!(signatures.contains(*signature), "{owner} lacks {signature}");
        }
    }
}

#[test]
fn lab_and_formal_use_the_native_activity_and_the_declared_jni_signatures() {
    for lab in [true, false] {
        let mut callbacks = vec![ActivityResult, Click];
        if !lab {
            callbacks.extend([GpuiIme, GpuiAccessibility]);
        }
        let dex = Dex(generate("dev.gpui.mobile.GpuiActivity", &callbacks).unwrap());
        assert_eq!(dex.word(96), if lab { 1 } else { 5 });
        dex.check(
            "Ldev/gpui/mobile/GpuiActivity;",
            "Landroid/app/NativeActivity;",
            "Landroid/view/View$OnClickListener;",
            &[
                "onActivityResult(IILandroid/content/Intent;)V",
                "onClick(Landroid/view/View;)V",
            ],
        );
        if lab {
            continue;
        }
        dex.check("Lio/github/mcbsmartboy/mcbtodo/bridge/GpuiInput;", "Landroid/widget/EditText;", "", &[
            "onCreateInputConnection(Landroid/view/inputmethod/EditorInfo;)Landroid/view/inputmethod/InputConnection;",
            "onKeyPreIme(ILandroid/view/KeyEvent;)Z"
        ]);
        dex.check(
            "Lio/github/mcbsmartboy/mcbtodo/bridge/GpuiConnection;",
            "Landroid/view/inputmethod/InputConnectionWrapper;",
            "",
            &[
                "beginBatchEdit()Z",
                "endBatchEdit()Z",
                "setComposingText(Ljava/lang/CharSequence;I)Z",
                "setComposingRegion(II)Z",
                "finishComposingText()Z",
                "commitText(Ljava/lang/CharSequence;I)Z",
                "setSelection(II)Z",
                "deleteSurroundingText(II)Z",
                "deleteSurroundingTextInCodePoints(II)Z",
                "sendKeyEvent(Landroid/view/KeyEvent;)Z",
                "performEditorAction(I)Z",
            ],
        );
        dex.check("Lio/github/mcbsmartboy/mcbtodo/bridge/GpuiAccessibility;", "Landroid/view/View$AccessibilityDelegate;", "Landroid/view/View$OnHoverListener;", &[
            "getAccessibilityNodeProvider(Landroid/view/View;)Landroid/view/accessibility/AccessibilityNodeProvider;",
            "onHover(Landroid/view/View;Landroid/view/MotionEvent;)Z"
        ]);
        dex.check(
            "Lio/github/mcbsmartboy/mcbtodo/bridge/GpuiProvider;",
            "Landroid/view/accessibility/AccessibilityNodeProvider;",
            "",
            &[
                "createAccessibilityNodeInfo(I)Landroid/view/accessibility/AccessibilityNodeInfo;",
                "findFocus(I)Landroid/view/accessibility/AccessibilityNodeInfo;",
                "performAction(IILandroid/os/Bundle;)Z",
            ],
        );
    }
}
