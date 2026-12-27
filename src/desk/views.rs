//! One Android Surface, independent Desktop entities. Only the selected view
//! participates in GPUI rendering and receives input. SQLite stays with the owner.
use super::*;
use crate::components::{colors, column, control, row};
use crate::icons::{Icon, icon};
use gpui_kit::{
    EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, div, px, rgb,
};

pub(super) const STRIP: f32 = 40.;

actions!(desktop_views, [NextView, PreviousView]);

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-tab", NextView, Some("DesktopViews")),
        KeyBinding::new("ctrl-shift-tab", PreviousView, Some("DesktopViews")),
    ]);
}

pub(super) struct Placement {
    pub visible: bool,
    pub multiple: bool,
}
impl Default for Placement {
    fn default() -> Self {
        Self {
            visible: true,
            multiple: false,
        }
    }
}

pub(super) enum ViewEvent {
    Open,
    Close,
}
impl EventEmitter<ViewEvent> for Workbench {}
impl Workbench {
    pub(super) fn spawn_view(&self, cx: &mut Context<Self>) {
        cx.emit(ViewEvent::Open);
    }
    fn operation(&self) -> i32 {
        if self.shown.pending_write().is_some() {
            2
        } else if self.sending || self.live.is_some() || self.queued.is_some() {
            1
        } else {
            0
        }
    }
}

struct Slot {
    app: Entity<Workbench>,
    focus: Option<FocusHandle>,
}

pub(crate) struct Views {
    slots: Vec<Slot>,
    selected: usize,
}

impl Views {
    pub(crate) fn new(
        desk: Desk,
        opening: Opening,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut views = Self {
            slots: Vec::new(),
            selected: 0,
        };
        let first = cx.new(|cx| Workbench::initial(desk, opening, w, cx));
        views.attach(first, w, cx);
        views
    }

    fn attach(&mut self, app: Entity<Workbench>, w: &mut Window, cx: &mut Context<Self>) {
        let key = app.entity_id().as_u64();
        let report = cx.global::<crate::AndroidHost>().notify;
        let mut last = app.read(cx).operation();
        report(key, last);
        cx.observe(&app, move |_, app, cx| {
            let state = app.read(cx).operation();
            if state != last {
                report(key, state);
                last = state;
            }
        })
        .detach();
        cx.subscribe_in(&app, w, move |views, source, event, w, cx| {
            if source != &views.current().app {
                return;
            }
            match event {
                ViewEvent::Open => views.open(w, cx),
                ViewEvent::Close => views.close(w, cx),
            }
        })
        .detach();
        self.slots.push(Slot { app, focus: None });
        self.selected = self.slots.len() - 1;
        let multiple = self.slots.len() > 1;
        self.current()
            .app
            .update(cx, |app, _| app.view.multiple = multiple);
        cx.notify();
    }

    fn current(&self) -> &Slot {
        &self.slots[self.selected]
    }

    fn leave(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let slot = &mut self.slots[self.selected];
        slot.focus = w.focused(cx);
        slot.app.update(cx, |app, cx| {
            app.view.visible = false;
            // Cancel pending document exports even if the SDK cursor is unchanged.
            cx.notify();
        });
    }

    fn resume(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let multiple = self.slots.len() > 1;
        let slot = &mut self.slots[self.selected];
        let previous = slot.focus.take();
        slot.app.update(cx, |app, cx| {
            app.view = Placement {
                multiple,
                visible: true,
            };
            app.window_title.clear();
            w.focus(previous.as_ref().unwrap_or(&app.focus), cx);
            // An inactive view may have missed writes from another view. Only
            // poll the SDK here. Do not replay any user action on activation.
            app.request(None, w, cx);
            cx.notify();
        });
        cx.notify();
    }

    fn open(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let build = self.current().app.read(cx).independent_builder();
        self.leave(w, cx);
        let app = cx.new(|cx| build(w, cx));
        self.attach(app, w, cx);
    }

    fn cycle(&mut self, forward: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.leave(w, cx);
        let count = self.slots.len();
        self.selected = (self.selected + if forward { 1 } else { count - 1 }) % count;
        self.resume(w, cx);
    }

    fn close(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.slots.len() == 1 {
            (cx.global::<crate::AndroidHost>().background)();
            return;
        }
        self.leave(w, cx);
        let removed = self.slots.remove(self.selected);
        (cx.global::<crate::AndroidHost>().notify)(removed.app.entity_id().as_u64(), 0);
        self.selected = self.selected.min(self.slots.len() - 1);
        self.resume(w, cx);
    }
}

impl Render for Views {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.current().app.clone();
        let mut content = column().size_full().bg(rgb(colors().bg));
        #[cfg(target_os = "android")]
        {
            // The tab strip and the active view share one system-safe rectangle.
            let screen = _window.viewport_size();
            let visible = _window.fully_visible_bounds();
            content = content
                .pt(visible.top())
                .pl(visible.left())
                .pb((screen.height - visible.bottom()).max(px(0.)))
                .pr((screen.width - visible.right()).max(px(0.)));
        }
        if self.slots.len() > 1 {
            content = content
                .key_context("DesktopViews")
                .on_action(cx.listener(|s, _: &NextView, w, cx| s.cycle(true, w, cx)))
                .on_action(cx.listener(|s, _: &PreviousView, w, cx| s.cycle(false, w, cx)));
            let button = |id: &'static str, image, label: &'static str| {
                control(id)
                    .h(px(STRIP))
                    .w(px(42.))
                    .aria_label(label)
                    .debug_selector(|| id.to_owned())
                    .child(icon(image, colors().subtle))
            };
            let strip =
                row()
                    .flex_none()
                    .h(px(STRIP))
                    .px_1()
                    .border_b_1()
                    .border_color(rgb(colors().border))
                    .bg(rgb(colors().panel))
                    .child(
                        button("prev-view", Icon::Left, "上一个视图")
                            .on_click(cx.listener(|s, _, w, cx| s.cycle(false, w, cx))),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(colors().text))
                            .child(format!("视图 {} / {}", self.selected + 1, self.slots.len())),
                    )
                    .child(
                        button("next-view", Icon::Right, "下一个视图")
                            .on_click(cx.listener(|s, _, w, cx| s.cycle(true, w, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        button("add-view", Icon::Duplicate, "新建独立视图").on_click(cx.listener(
                            |s, _, w, cx| {
                                s.current().app.update(cx, |app, cx| app.new_view(w, cx));
                            },
                        )),
                    )
                    .child(button("close-view", Icon::Close, "关闭当前视图").on_click(
                        cx.listener(|s, _, w, cx| {
                            s.current().app.update(cx, |app, cx| {
                                app.can_close(w, cx);
                            });
                        }),
                    ));
            content = content.child(strip);
        }
        content.child(div().flex_1().min_h_0().w_full().relative().child(app))
    }
}
