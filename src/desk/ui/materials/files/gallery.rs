//! A reply may name a candidate. Only an explicit inspection can produce a snapshot.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
mod camera;
use camera::{Camera, Frame};
const LIMIT: usize = 12;
const URI: &str = "data:image/png;base64,";

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desk::ui) enum Offer {
    Inline(Arc<str>),
    Project(String),
}

impl Offer {
    // The relative location distinguishes same-named results. Keep it in the
    // viewer only. The actual attachment still carries just a basename.
    fn inspector_label(&self, file: Option<&FilePart>) -> String {
        match (self, file) {
            (Self::Project(s), _) => s.clone(),
            (Self::Inline(_), Some(file)) => file.label(),
            _ => self.name().to_owned(),
        }
    }
    fn name(&self) -> &str {
        match self {
            Self::Inline(_) => "回复内嵌图片",
            Self::Project(s) => s,
        }
    }

    fn load(&self, desk: &Desk) -> Result<TurnAttachment> {
        match self {
            Self::Inline(encoded) => {
                let bytes = STANDARD.decode(encoded.as_ref())?;
                TurnAttachment::png(&bytes)
            }
            Self::Project(name) => project::delivery(&desk.project_picker_root()?, Path::new(name)),
        }
    }
}

/// Parse just completed replies. Never treat a command, plain prose, arbitrary
/// URI, code sample or raw HTML as an invitation to read a file.
pub(in crate::desk::ui) fn offers(source: &str) -> Arc<[Offer]> {
    use ::markdown::{ParseOptions, mdast::Node};
    if source.len() > 256 * 1024 || !source.contains("](") {
        return Arc::default();
    }
    let Ok(root) = ::markdown::to_mdast(source, &ParseOptions::gfm()) else {
        return Arc::default();
    };
    let mut out = vec![];
    let mut todo = vec![&root];
    while let Some(node) = todo.pop() {
        let url = match node {
            Node::Image(p) => &p.url,
            Node::Link(p) => &p.url,
            _ => {
                if let Some(children) = node.children() {
                    todo.extend(children.iter().rev());
                }
                continue;
            }
        };
        let choice = if let Some(v) = url
            .strip_prefix(URI)
            .filter(|s| !s.is_empty() && s.len() <= 256 * 1024)
            && matches!(node, Node::Image(_))
        {
            Offer::Inline(Arc::from(v))
        } else if project::candidate(url) {
            Offer::Project(url.to_owned())
        } else {
            continue;
        };
        if !out.contains(&choice) {
            out.push(choice)
        }
        if out.len() == LIMIT {
            break;
        }
    }
    out.into()
}

#[cfg(test)]
mod tests;

mod surface;

enum Source {
    Reply(Arc<chat::Anchor>),
    Attachments(Vec<FilePart>),
}
pub(in crate::desk::ui::materials) struct Gallery {
    token: Id,
    recipient: Recipient,
    source: Source,
    index: usize,
    ready: Option<FilePart>,
    reading: bool,
    failure: Option<&'static str>,
    pub(in crate::desk::ui::materials) notice: Option<String>,
    camera: Camera,
}

impl Gallery {
    fn valid(&self, app: &Workbench) -> bool {
        app.page == Page::Chat
            && app.materials.open
            && !app.read_denied
            && !app.sending
            && app.offline.is_none()
            && !app.parked()
            && self.recipient == Recipient::current(&app.shown)
            && match &self.source {
                Source::Reply(anchor) => anchor.matches(app),
                Source::Attachments(list) => list
                    .iter()
                    .all(|p| app.materials.files.iter().any(|f| f.key == p.key)),
            }
    }
    fn count(&self) -> usize {
        match &self.source {
            Source::Reply(a) => a.offers.len(),
            Source::Attachments(v) => v.len(),
        }
    }
    fn offer(&self) -> Option<&Offer> {
        match &self.source {
            Source::Reply(a) => a.offers.get(self.index),
            Source::Attachments(_) => None,
        }
    }
    fn select(&mut self, index: usize) {
        self.token = Id::new_v4();
        self.index = index;
        self.camera = Camera::default();
        self.failure = None;
        self.notice = None;
        self.reading = false;
        self.ready = match &self.source {
            Source::Attachments(v) => v.get(index).cloned(),
            Source::Reply(_) => None,
        };
    }
}

impl Workbench {
    pub(in crate::desk::ui) fn delivery_strip(
        &self,
        key: &Arc<chat::Anchor>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let first = key.offers.first()?;
        let name = first.name().rsplit('/').next()?.to_owned();
        let n = key.offers.len();
        let caption = if n == 1 {
            name
        } else {
            format!("{n} 份 · {name} 等")
        };
        let key = key.clone();
        let id = key.index;
        Some(
            row().min_w_0().child(
                control(("reply-deliveries", id))
                    .min_w_0()
                    .px_2()
                    .border_1()
                    .border_color(rgb(colors().border))
                    .h(px(if self.viewport_width() < 700. {
                        44.
                    } else {
                        32.
                    }))
                    .child(icon(Icon::File, colors().muted))
                    .child("查看交付")
                    .child(div().min_w_0().truncate().child(caption))
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if key.matches(app)
                            && !app.materials.open
                            && !app.parked()
                            && !app.sending
                            && app.offline.is_none()
                            && app.begin_materials(w, cx)
                        {
                            app.show_deliveries(Source::Reply(key.clone()), 0, cx);
                        }
                    })),
            ),
        )
    }

    pub(in crate::desk::ui::materials::files) fn inspect_attachment(
        &mut self,
        key: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.materials.open
            || self.materials.preview != Some(key)
            || self.materials.pending.is_some()
        {
            return;
        }
        let list: Vec<_> = self
            .materials
            .files
            .iter()
            .filter(|f| f.thumbnail.is_some())
            .cloned()
            .collect();
        if let Some(index) = list.iter().position(|f| f.key == key) {
            w.focus(&self.focus, cx);
            self.show_deliveries(Source::Attachments(list), index, cx);
        }
    }

    fn show_deliveries(&mut self, source: Source, index: usize, cx: &mut Context<Self>) {
        let mut gallery = Gallery {
            token: Id::nil(),
            recipient: Recipient::current(&self.shown),
            source,
            index,
            ready: None,
            reading: false,
            failure: None,
            notice: None,
            camera: Camera::default(),
        };
        if gallery.valid(self) && index < gallery.count() {
            gallery.select(index);
            self.materials.gallery = Some(gallery);
            self.start_image(cx);
            cx.notify();
        }
    }

    fn looking(&self, token: Id) -> bool {
        self.materials
            .gallery
            .as_ref()
            .is_some_and(|g| g.token == token && g.valid(self))
    }

    fn start_image(&mut self, cx: &mut Context<Self>) {
        if let Some(g) = self.materials.gallery.as_ref()
            && matches!(g.offer(), Some(Offer::Inline(_)))
        {
            self.read_delivery(g.token, cx);
        }
    }

    fn read_delivery(&mut self, token: Id, cx: &mut Context<Self>) {
        if !self.looking(token) {
            return;
        }
        let gallery = self.materials.gallery.as_mut().unwrap();
        if gallery.reading || gallery.ready.is_some() {
            return;
        }
        let Some(offer) = gallery.offer().cloned() else {
            return;
        };
        let desk = self.shown.clone();
        gallery.reading = true;
        gallery.failure = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { offer.load(&desk) }).await;
            let _ = this.update(cx, |a, cx| {
                if a.looking(token) {
                    let g = a.materials.gallery.as_mut().unwrap();
                    g.reading = false;
                    match result {
                        Ok(data) => g.ready = Some(FilePart::new(data)),
                        Err(_) => {
                            g.failure = Some(if matches!(g.offer(), Some(Offer::Inline(_))) {
                                "此内嵌图片无法安全解码。"
                            } else {
                                "当前项目不能提供这个文件，请核对位置、授权与文件类型。"
                            })
                        }
                    }
                    cx.notify()
                }
            });
        })
        .detach()
    }

    fn step_delivery(&mut self, token: Id, step: isize, cx: &mut Context<Self>) {
        if !self.looking(token) {
            return;
        }
        let g = self.materials.gallery.as_mut().unwrap();
        let next = g.index.saturating_add_signed(step);
        if next != g.index && next < g.count() && !g.reading {
            g.select(next);
            self.start_image(cx);
            cx.notify()
        }
    }

    fn finish_gallery(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(g) = self.materials.gallery.take()
            && g.valid(self)
            && matches!(&g.source, Source::Attachments(_))
        {
            self.materials.preview = g.ready.map(|p| p.key);
            cx.notify();
        } else {
            self.close_context_sheet(w, cx);
        }
    }

    fn attach_delivery(&mut self, token: Id, w: &mut Window, cx: &mut Context<Self>) {
        if !self.looking(token) {
            return;
        }
        let Some(file) = self
            .materials
            .gallery
            .as_ref()
            .and_then(|g| g.ready.clone())
        else {
            return;
        };
        let Some(pending) = self.pick_snapshot(w, cx) else {
            if let Some(g) = &mut self.materials.gallery {
                g.notice = self.materials.warning.take();
            }
            return;
        };
        self.materials.gallery = None;
        self.receive_files(pending, Ok(vec![file.data]), cx);
        self.refresh_room(w, cx);
    }
}
