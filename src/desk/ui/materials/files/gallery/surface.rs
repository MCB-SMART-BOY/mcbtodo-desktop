//! Keep reading, quoting and sending separate. The popup never grants a new
//! filesystem root or resolves a path when it is drawn or paged through.
use super::*;
use gpui_kit::{
    AppContext as _, DragMoveEvent, KeyDownEvent, Pixels, Point, ScrollEvent, StyledImage,
};
use std::cell::Cell;

struct Pan(Cell<Point<Pixels>>);
struct Hand;
impl Render for Hand {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(1.)).cursor_grabbing()
    }
}

#[derive(Clone, Copy)]
struct Plane {
    token: Id,
    frame: Frame,
}

impl Plane {
    fn shift(
        self,
        a: &mut Workbench,
        motion: impl FnOnce(&mut Camera),
        cx: &mut Context<Workbench>,
    ) {
        if !a.looking(self.token) {
            return;
        }
        let Some(g) = a.materials.gallery.as_mut() else {
            return;
        };
        motion(&mut g.camera);
        cx.stop_propagation();
        cx.notify();
    }

    fn zoom(self, a: &mut Workbench, factor: f32, cx: &mut Context<Workbench>) {
        self.shift(
            a,
            |c| c.zoom_to(self.frame, Some(c.scale(self.frame) * factor)),
            cx,
        );
    }

    fn viewport(
        self,
        image: Arc<Image>,
        camera: Camera,
        cx: &mut Context<Workbench>,
    ) -> Stateful<Div> {
        let scale = camera.scale(self.frame);
        let offset = camera.offset(self.frame);
        let span = self.frame.image;
        let (w, h) = (span.0 * scale, span.1 * scale);
        div()
            .id("delivery-image")
            .flex_none()
            .relative()
            .overflow_hidden()
            .w_full()
            .h(px(self.frame.view.1))
            .bg(rgb(colors().soft))
            .rounded(px(5.))
            .cursor_grab()
            .on_drag(Pan(Cell::default()), |p, _, w, cx| {
                p.0.set(w.mouse_position());
                cx.new(|_| Hand)
            })
            .on_drag_move(cx.listener(move |a, e: &DragMoveEvent<Pan>, _, cx| {
                let delta = e.event.position - e.drag(cx).0.replace(e.event.position);
                self.shift(a, |c| c.pan_by(self.frame, delta), cx);
            }))
            .on_scroll(cx.listener(move |a, e: &ScrollEvent, _, cx| {
                let delta = e.delta.pixel_delta(px(36.));
                if e.modifiers.control {
                    self.zoom(a, (f32::from(delta.y) / 320.).clamp(-0.35, 0.35).exp(), cx);
                } else {
                    self.shift(a, |c| c.pan_by(self.frame, delta), cx);
                }
            }))
            .on_pinch(cx.listener(move |a, e: &gpui_kit::PinchEvent, _, cx| {
                self.zoom(a, 1. + e.delta, cx);
            }))
            .child(
                div()
                    .absolute()
                    .left(gpui_kit::relative(0.5))
                    .top(gpui_kit::relative(0.5))
                    .child(
                        img(image)
                            .absolute()
                            .w(px(w))
                            .h(px(h))
                            .left(offset.x - px(w * 0.5))
                            .top(offset.y - px(h * 0.5))
                            .object_fit(gpui_kit::ObjectFit::Contain),
                    ),
            )
    }

    fn controls(self, camera: Camera, cx: &mut Context<Workbench>) -> Div {
        let pct = format!("{:.0}%", 100. * camera.scale(self.frame));
        row()
            .gap_1()
            .justify_center()
            .flex_none()
            .child(
                control("delivery-out")
                    .h(px(36.))
                    .min_w(px(36.))
                    .aria_label("缩小")
                    .child("−")
                    .on_click(cx.listener(move |a, _, _, cx| self.zoom(a, 0.8, cx))),
            )
            .child(caption(pct).min_w(px(46.)).text_center())
            .child(
                control("delivery-in")
                    .h(px(36.))
                    .min_w(px(36.))
                    .aria_label("放大")
                    .child("+")
                    .on_click(cx.listener(move |a, _, _, cx| self.zoom(a, 1.25, cx))),
            )
            .child(
                control("delivery-fit")
                    .h(px(36.))
                    .child("适应")
                    .on_click(cx.listener(move |a, _, _, cx| {
                        self.shift(a, |c| c.zoom_to(self.frame, None), cx);
                    })),
            )
            .child(
                control("delivery-actual")
                    .h(px(36.))
                    .child("1:1")
                    .aria_label("原尺寸")
                    .on_click(cx.listener(move |a, _, _, cx| {
                        self.shift(a, |c| c.zoom_to(self.frame, Some(1.)), cx)
                    })),
            )
    }
}

impl Gallery {
    fn heading(&self, valid: bool, cx: &mut Context<Workbench>) -> Div {
        let token = self.token;
        let c = colors();
        let mut bar = row().min_w_0().flex_none().gap_1();
        if valid {
            let label = self
                .offer()
                .map(|o| o.inspector_label(self.ready.as_ref()))
                .or_else(|| self.ready.as_ref().map(FilePart::label))
                .unwrap_or_default();
            bar = bar.child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label.clone())
                    .id("delivery-location")
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(w, cx)
                    }),
            );
            if self.count() > 1 {
                for (by, ic, label) in [(-1, Icon::Left, "上一份"), (1, Icon::Right, "下一份")]
                {
                    if by == 1 {
                        bar = bar.child(
                            caption(format!("{} / {}", self.index + 1, self.count())).flex_none(),
                        );
                    }
                    let can = !self.reading
                        && self
                            .index
                            .checked_add_signed(by)
                            .is_some_and(|pos| pos < self.count());
                    bar = bar.child(if can {
                        control(label)
                            .size(px(36.))
                            .px_0()
                            .aria_label(label)
                            .child(icon(ic, c.text))
                            .on_click(
                                cx.listener(move |a, _, _, cx| a.step_delivery(token, by, cx)),
                            )
                            .into_any_element()
                    } else {
                        row()
                            .size(px(36.))
                            .justify_center()
                            .opacity(0.4)
                            .child(icon(ic, c.muted))
                            .into_any_element()
                    });
                }
            }
        } else {
            bar = bar.child(div().flex_1().child("预览已关闭"));
        }
        bar.child(
            control("delivery-close")
                .aria_label("关闭预览")
                .size(px(36.))
                .px_0()
                .child(icon(Icon::Close, c.subtle))
                .on_click(cx.listener(|a, _, w, cx| a.finish_gallery(w, cx))),
        )
    }

    fn read_prompt(&self, app: &Workbench, cx: &mut Context<Workbench>) -> Div {
        let mut content = column().w_full().flex_none().p_3().gap_3().items_start();
        if self.reading {
            return content.child(caption("正在读取…"));
        }
        if let Some(issue) = self.failure {
            content = content.child(
                caption(issue)
                    .whitespace_normal()
                    .text_color(rgb(colors().amber)),
            );
        }
        let Some(Offer::Project(relative)) = self.offer() else {
            return content;
        };
        let Some(project) = app.shown.agent_project() else {
            return content
                .child(
                    caption("回复提到一个项目文件。当前会话没有启用本机项目，未读取文件。")
                        .whitespace_normal(),
                )
                .child(div().whitespace_normal().child(relative.clone()));
        };
        let token = self.token;
        content
            .child(caption("当前项目").text_size(px(12.)))
            .child(
                div()
                    .whitespace_normal()
                    .child(project.path().display().to_string()),
            )
            .child(caption("回复提到的相对路径"))
            .child(div().whitespace_normal().child(relative.clone()))
            .child(caption("只读取一次本地快照。预览不会把文件发给任何人。").whitespace_normal())
            .child(
                outline("delivery-fetch")
                    .child("读取并预览")
                    .on_click(cx.listener(move |a, _, _, cx| a.read_delivery(token, cx))),
            )
    }

    fn ready_footer(&self, app: &Workbench, file: &FilePart, cx: &mut Context<Workbench>) -> Div {
        let token = self.token;
        let mut actions = row().flex_none().flex_wrap().justify_end().gap_2();
        if file.is_markdown() {
            let raw = app.materials.raw_preview == Some(token);
            actions = actions.child(
                control("delivery-read-mode")
                    .h(px(36.))
                    .child(if raw { "阅读排版" } else { "核对原文" })
                    .on_click(cx.listener(move |a, _, _, cx| {
                        if a.looking(token) {
                            a.materials.raw_preview = (!raw).then_some(token);
                            cx.notify();
                        }
                    })),
            );
        }
        if app.can_write() && !app.shown.confirm && !app.parked() {
            let data = file.data.clone();
            actions = actions.child(
                control("delivery-note")
                    .child("摘到手帐草稿")
                    .h(px(36.))
                    .on_click(cx.listener(move |a, event: &gpui_kit::ClickEvent, w, cx| {
                        if event.click_count() == 1 && a.looking(token) {
                            a.file_to_note(&data, move |a| a.looking(token), w, cx);
                        }
                    })),
            );
        }
        if matches!(self.source, Source::Reply(_))
            && app.shown.agent_name() != "local"
            && app.shown.agent_access().focus
        {
            actions = actions.child(
                outline("delivery-attach")
                    .child("附到草稿")
                    .h(px(36.))
                    .on_click(cx.listener(move |a, _, w, cx| a.attach_delivery(token, w, cx))),
            );
        }
        let status = if matches!(self.source, Source::Reply(_)) {
            "本机预览"
        } else {
            "本轮附件"
        };
        let mut footer = column().gap_1().flex_none().child(
            row()
                .min_w_0()
                .flex_wrap()
                .justify_between()
                .gap_1()
                .child(caption(format!("{status} · {} 字节", file.data.bytes())))
                .child(actions),
        );
        if let Some(warning) = &self.notice {
            footer = footer.child(
                caption(warning.clone())
                    .text_color(rgb(colors().amber))
                    .whitespace_normal(),
            );
        }
        footer
    }
}

impl Workbench {
    pub(in crate::desk::ui::materials) fn delivery_sheet(
        &self,
        g: &Gallery,
        body: Div,
        width: f32,
        height: f32,
        density: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let valid = g.valid(self);
        let w = (width - 24.).clamp(100., 980.);
        let h = (height - 24.).max(120.);
        let area = (
            (w - 30.).max(1.),
            (h - if w < 450. { 231. } else { 188. }).clamp(72., 650.),
        );
        let mut shell = dialog_surface("delivery-view")
            .w(px(w))
            .max_h(px(h))
            .p(px(14.))
            .gap(px(10.))
            .child(g.heading(valid, cx));
        let mut plane = None;
        if !valid {
            shell = shell.child(
                caption("原会话、接收方或可见范围有变化。请回到会话重新选择。").whitespace_normal(),
            );
        } else if let Some(file) = &g.ready {
            if let (Some(image), Some(dimensions)) = (&file.thumbnail, file.data.dimensions()) {
                let p = Plane {
                    token: g.token,
                    frame: Frame::on_display(dimensions, area, density),
                };
                plane = Some(p);
                shell = shell
                    .child(p.viewport(image.clone(), g.camera, cx))
                    .child(p.controls(g.camera, cx));
            } else if let Some((_, text)) = file.data.as_text() {
                let content = if file.is_markdown() && self.materials.raw_preview != Some(g.token) {
                    crate::reading::body("delivery-markdown", text)
                } else {
                    div().whitespace_normal().child(text.to_owned())
                };
                shell = shell.child(
                    div()
                        .id(format!("delivery-text-{}", g.token))
                        .w_full()
                        .min_w_0()
                        .max_h(px(area.1))
                        .overflow_y_scroll()
                        .p_3()
                        .text_size(px(14.))
                        .line_height(px(23.))
                        .bg(rgb(colors().soft))
                        .child(content),
                );
            }
            shell = shell.child(g.ready_footer(self, file, cx));
        } else {
            shell = shell.child(g.read_prompt(self, cx));
        }
        let token = g.token;
        window_content()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |a, e: &KeyDownEvent, w, cx| {
                let k = &e.keystroke;
                if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
                    return;
                }
                match k.key.as_str() {
                    "escape" if !e.is_held => a.finish_gallery(w, cx),
                    "left" => a.step_delivery(token, -1, cx),
                    "right" => a.step_delivery(token, 1, cx),
                    "0" | "1" | "+" | "=" | "-" if plane.is_some() => {
                        let p = plane.unwrap();
                        match k.key.as_str() {
                            "0" => p.shift(a, |c| c.zoom_to(p.frame, None), cx),
                            "1" => p.shift(a, |c| c.zoom_to(p.frame, Some(1.)), cx),
                            "-" => p.zoom(a, 0.8, cx),
                            _ => p.zoom(a, 1.25, cx),
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(self.header(width, cx))
            .child(body)
            .children(crate::components::backdrop::layer(true))
            .child(Self::dismissible(shell, cx, Self::finish_gallery))
    }
}
