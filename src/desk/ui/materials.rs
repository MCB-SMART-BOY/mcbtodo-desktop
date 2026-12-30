//! Explicit references live alongside the editable message. The editor never holds a
//! synthesized slash command, and a delayed read cannot attach to another conversation.
use super::*;
use gpui_kit::prelude::FluentBuilder as _;
mod mentions;
#[cfg(target_os = "linux")]
pub(super) use mentions::PendingMention;

#[cfg(target_os = "linux")]
mod files;
#[cfg(target_os = "linux")]
pub(in crate::desk) use files::FileRecovery;
#[cfg(target_os = "linux")]
pub(super) use files::gallery::{Offer, offers};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::desk::ui) struct Mention {
    pub(in crate::desk::ui) key: String,
    pub(in crate::desk::ui) title: String,
    pub(in crate::desk::ui) detail: String,
}

fn work_summary(row: &mcbtodo_client::model::workspace::Row) -> String {
    format!(
        "{} · {}",
        inspect::status(row).0,
        row.item
            .due
            .map(|d| format!("{d} 截止"))
            .unwrap_or_else(|| "无截止日".into())
    )
}

/// The lookup and composer carry a typed identity, never a row index or a
/// copied search snippet. A revision is part of the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SearchSource {
    Work {
        id: Id,
        rev: u64,
    },
    Note {
        id: Id,
        revision: Id,
    },
    #[cfg(feature = "inbox")]
    Inbox {
        id: Id,
        rev: u64,
    },
}

impl SearchSource {
    pub(super) fn id(self) -> Id {
        match self {
            Self::Work { id, .. } | Self::Note { id, .. } => id,
            #[cfg(feature = "inbox")]
            Self::Inbox { id, .. } => id,
        }
    }
    pub(super) fn label(self) -> (&'static str, Icon) {
        match self {
            Self::Work { .. } => ("工作", Icon::List),
            Self::Note { .. } => ("资料", Icon::Book),
            #[cfg(feature = "inbox")]
            Self::Inbox { .. } => ("收件", Icon::Inbox),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) source: SearchSource,
    pub(super) title: String,
}
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Material {
    pub(super) target: Target,
    pub(super) excerpt: String,
}
impl Material {
    fn strip_label(&self) -> String {
        format!(
            "{} · {}",
            self.target.source.label().0,
            crate::reading::plain(&self.target.title)
        )
    }
}

#[derive(Default)]
pub(in crate::desk) struct Materials {
    #[cfg(target_os = "linux")]
    gallery: Option<files::gallery::Gallery>,
    #[cfg(target_os = "linux")]
    browser: Option<files::project::Browser>,
    #[cfg(target_os = "linux")]
    project_hints: Option<files::project::Hints>,
    #[cfg(target_os = "linux")]
    project_lookup: Option<gpui_kit::Task<()>>,
    #[cfg(target_os = "linux")]
    files: Vec<files::FilePart>,
    pub(super) open: bool,
    pub(super) preparing: Option<Observation>,
    mentions: std::cell::RefCell<Option<mentions::Batch>>,
    items: Vec<Material>,
    passages: HashMap<Id, std::ops::Range<usize>>,
    pending: Option<Id>,
    warning: Option<String>,
    recipient: Option<Recipient>,
    preview: Option<Id>,
    raw_preview: Option<Id>,
    filter: &'static str,
}

#[derive(PartialEq, Eq)]
pub(super) struct Recipient {
    root: Id,
    epoch: Id,
    actor: Id,
    session: Option<Id>,
    scope: Id,
    chat: Id,
    agent: String,
    project: Option<mcbtodo_client::desk::AgentProject>,
    model: Option<(String, bool)>,
    endpoint: Option<String>,
    service: Option<Id>,
}
impl Recipient {
    pub(super) fn current(d: &Desk) -> Self {
        Self {
            root: d.view.cursor.root,
            epoch: d.view.cursor.epoch,
            actor: d.user_id(),
            session: d.session_id(),
            scope: d.scope,
            chat: d.conversation_id(),
            agent: d.agent_name().to_owned(),
            project: d.agent_project().cloned(),
            model: d.active_model().map(|(m, p)| (m.to_string(), p)),
            endpoint: d.active_endpoint().map(str::to_owned),
            service: d.active_service_id(),
        }
    }
}
impl Materials {
    /// Only finalized attachments can follow the draft to a parked tab.
    pub(in crate::desk::ui) fn park(&mut self) {
        self.pending = None;
        self.preparing = None;
        self.mentions.take();
        #[cfg(target_os = "linux")]
        {
            self.project_hints = None;
            self.project_lookup = None;
        }
    }

    fn count(&self) -> usize {
        let count = self.items.len();
        #[cfg(target_os = "linux")]
        let count = count + self.files.len();
        count
    }
    pub(in crate::desk) fn is_empty(&self) -> bool {
        self.count() == 0
    }
    fn remove(&mut self, id: Id) {
        self.items.retain(|r| r.target.source.id() != id);
        self.passages.remove(&id);
        self.preview = None;
        self.warning = None;
        if self.is_empty() {
            self.recipient = None;
        }
    }
    fn add(&mut self, target: Target, body: &str, desk: &Desk) {
        self.remove(target.source.id());
        self.recipient
            .get_or_insert_with(|| Recipient::current(desk));
        self.items.push(Material {
            target,
            excerpt: excerpt(body),
        });
    }
}

const CHANGED_PASSAGE: &str = "文档版本或可见范围已变化，请移除旧选段，重新核对原文后再附加。";

impl Materials {
    // Preserve the exact selection, including indentation. Never substitute
    // the document prefix when rich-text rendering changed the selected text.
    fn passage(
        target: Target,
        body: &str,
        selection: &str,
    ) -> Result<(Material, std::ops::Range<usize>), &'static str> {
        let SearchSource::Note { .. } = target.source else {
            return Err(CHANGED_PASSAGE);
        };
        if selection.trim().is_empty() || selection.contains('\0') {
            return Err("请先在文档正文中选中一段文字。");
        }
        if selection.len() >= MATERIAL_LIMIT {
            return Err("选段过长，请缩短后再附加。");
        }
        let Some(start) = body.find(selection) else {
            return Err("无法在原文中核对选段，请在同一段中重新选择连续文字。");
        };
        let item = Material {
            target,
            excerpt: selection.to_owned(),
        };
        if MaterialBudget::measure("", std::slice::from_ref(&item)).0 >= MATERIAL_LIMIT {
            return Err("选段和标题过长，请缩短选段后再附加。");
        }
        Ok((item, start..start + selection.len()))
    }

    fn add_passage(
        &mut self,
        (item, range): (Material, std::ops::Range<usize>),
        desk: &Desk,
    ) -> Result<(), &'static str> {
        let id = item.target.source.id();
        let recipient = Recipient::current(desk);
        if self.recipient.as_ref().is_some_and(|r| *r != recipient) {
            return Err("请先在会话中核对已有材料的接收方。");
        }
        self.remove(id);
        self.recipient = Some(recipient);
        self.passages.insert(id, range);
        self.items.push(item);
        Ok(())
    }

    fn passage_matches(&self, item: &Material, current: Option<Id>, body: Option<&str>) -> bool {
        let SearchSource::Note { id, revision } = item.target.source else {
            return true;
        };
        let Some(range) = self.passages.get(&id) else {
            return true;
        };
        // A parked document may no longer have a cached body. Its revision
        // must still be present in the current authorized inventory.
        current == Some(revision)
            && body.is_none_or(|s| s.get(range.clone()) == Some(&item.excerpt))
    }
}

fn excerpt(text: &str) -> String {
    let text = text.trim();
    if text.len() <= 1024 {
        return text.to_owned();
    }
    format!("{}…（节选）", &text[..text.floor_char_boundary(1024)])
}

const MATERIAL_LIMIT: usize = 4096;

// The editor and dispatch share the exact composed text, including markup,
// separators and the excerpt suffix. Files and images travel separately.
fn parts<'a>(line: &'a str, items: &'a [Material]) -> impl Iterator<Item = &'a str> {
    std::iter::once(line).chain(items.iter().flat_map(|m| {
        [
            "\n\n【",
            m.target.source.label().0,
            " · ",
            &m.target.title,
            "】\n",
            &m.excerpt,
        ]
    }))
}

#[derive(Clone, Copy)]
pub(super) struct MaterialBudget(usize);

impl MaterialBudget {
    const OVER: &'static str = "正文和所选材料超过 4096 字节，请减少材料或缩短正文。";

    fn measure(line: &str, items: &[Material]) -> Self {
        Self(parts(line, items).map(str::len).sum())
    }

    pub(super) fn reason(self) -> Option<&'static str> {
        (self.0 > MATERIAL_LIMIT).then_some(Self::OVER)
    }

    fn indicator(self) -> impl IntoElement {
        let over = self.reason().is_some();
        let hint = self
            .reason()
            .unwrap_or("正文、材料标题和节选的 UTF-8 字节数。文件和图片另计。");
        let prefix = if over { "超限 " } else { "" };
        caption(format!("{prefix}{}/{MATERIAL_LIMIT} 字节", self.0))
            .id("material-budget")
            .flex_none()
            .text_size(px(11.))
            .when(over, |d| d.text_color(rgb(colors().amber)))
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(hint).build(w, cx))
    }
}

impl Materials {
    pub(super) fn reconcile_limit(&self, line: &str, error: &mut Option<String>) {
        if error.as_deref() == Some(MaterialBudget::OVER)
            && self.budget(line).and_then(MaterialBudget::reason).is_none()
        {
            *error = None;
        }
    }

    pub(super) fn budget(&self, line: &str) -> Option<MaterialBudget> {
        // Blank drafts and slash pickers never enter ordinary composition.
        let trimmed = line.trim_start();
        if self.items.is_empty() || trimmed.is_empty() || trimmed.starts_with('/') {
            return None;
        }
        Some(MaterialBudget::measure(line, &self.items))
    }
}

fn compose(line: &str, items: &[Material]) -> Result<String, &'static str> {
    if items.is_empty() {
        return Ok(line.to_owned());
    }
    if line.trim().is_empty() || line.trim_start().starts_with('/') {
        return Err("材料只附在普通消息中。执行命令前请先移除材料。");
    }
    let budget = MaterialBudget::measure(line, items);
    if let Some(reason) = budget.reason() {
        return Err(reason);
    }
    let mut out = String::with_capacity(budget.0);
    out.extend(parts(line, items));
    Ok(out)
}

impl Workbench {
    fn targets(&self) -> Vec<Target> {
        let mut result: Vec<_> = self
            .shown
            .view
            .rows
            .iter()
            .filter(|r| !r.item.inbox)
            .map(|r| Target {
                source: SearchSource::Work {
                    id: r.item.id,
                    rev: r.item.rev,
                },
                title: r.item.title.clone(),
            })
            .collect();
        if let Some(e) = self.room.visible_env(&self.shown) {
            let rev: HashMap<_, _> = e.resources.iter().map(|r| (r.id, r.revision)).collect();
            result.extend(
                self.resource_titles()
                    .into_iter()
                    .filter_map(|(id, title)| {
                        Some(Target {
                            source: SearchSource::Note {
                                id,
                                revision: *rev.get(&id)?,
                            },
                            title,
                        })
                    }),
            );
        }
        #[cfg(feature = "inbox")]
        result.extend(self.inbox_entries().map(|(_, item)| Target {
            source: SearchSource::Inbox {
                id: item.id,
                rev: item.rev,
            },
            title: item.title.clone(),
        }));
        result
    }
    fn material_text(&self, t: &Target) -> Option<String> {
        match t.source {
            SearchSource::Work { .. } => self
                .shown
                .view
                .rows
                .iter()
                .find(|r| r.item.id == t.source.id() && !r.item.inbox)
                .map(work_summary),
            SearchSource::Note { revision: rev, .. } => {
                self.source_text(t.source.id(), rev).map(str::to_owned)
            }
            #[cfg(feature = "inbox")]
            SearchSource::Inbox { .. } => self.inbox_reference(t.source.id()),
        }
    }
    fn stale_passage(&self, item: &Material) -> bool {
        let SearchSource::Note { id, revision } = item.target.source else {
            return false;
        };
        if !self.materials.passages.contains_key(&id) {
            return false;
        }
        let current = self
            .room
            .visible_env(&self.shown)
            .and_then(|e| e.resources.iter().find(|r| r.id == id))
            .map(|r| r.revision);
        self.read_denied
            || !self
                .materials
                .passage_matches(item, current, self.source_text(id, revision))
    }

    pub(super) fn passage_warning(&self) -> Option<&'static str> {
        self.materials
            .items
            .iter()
            .any(|item| self.stale_passage(item))
            .then_some(CHANGED_PASSAGE)
    }

    pub(in crate::desk) fn message_with_materials(
        &self,
        line: &str,
    ) -> Result<String, &'static str> {
        let m = &self.materials;
        if m.pending.is_some() || m.open {
            return Err("请先完成材料选择。");
        }
        if m.is_empty() {
            return Ok(line.to_string());
        }
        if self.read_denied
            || self.shown.agent_name() != "local" && !self.shown.agent_access().focus
        {
            return Err("当前接收方无权接收工作区材料。请移除材料或核对共享权限。");
        }
        if m.recipient.as_ref() != Some(&Recipient::current(&self.shown)) {
            return Err("接收方已变化，请打开材料列表，核对接收方并确认。");
        }
        #[cfg(target_os = "linux")]
        m.verify_files(line, &self.shown)?;
        if let Some(reason) = self.passage_warning() {
            return Err(reason);
        }
        let current = self.targets();
        for item in &m.items {
            if !current.contains(&item.target)
                || (!matches!(item.target.source, SearchSource::Note { .. })
                    && self
                        .material_text(&item.target)
                        .is_none_or(|body| excerpt(&body) != item.excerpt))
            {
                return Err("材料内容、版本或可见范围已变化，请移除旧材料并重新选择。");
            }
        }
        compose(line, &m.items)
    }

    fn toggle_material(&mut self, t: Target, cx: &mut Context<Self>) {
        if self.sending || self.read_denied || self.materials.pending.is_some() {
            return;
        }
        self.chat_panels.cancel_timing();
        self.error = None;
        if self
            .materials
            .items
            .iter()
            .any(|m| m.target.source.id() == t.source.id())
        {
            self.materials.remove(t.source.id());
        } else if self.targets().contains(&t) {
            if let Some(body) = self.material_text(&t) {
                self.materials.add(t, &body, &self.shown);
            } else if let SearchSource::Note { revision: rev, .. } = t.source {
                let desk = self.shown.clone();
                let recipient = Recipient::current(&desk);
                let ticket = Id::new_v4();
                self.materials.pending = Some(ticket);
                cx.spawn(async move |this, cx| {
                    let id = t.source.id();
                    let body = cx
                        .background_spawn(async move { desk.read_resource(id, rev) })
                        .await;
                    let _ = this.update(cx, |a, cx| {
                        if a.materials.pending != Some(ticket) {
                            return;
                        }
                        a.materials.pending = None;
                        if let Ok(body) = body
                            && !a.read_denied
                            && a.offline.is_none()
                            && recipient == Recipient::current(&a.shown)
                            && a.targets().contains(&t)
                        {
                            a.materials.add(t, &body, &a.shown);
                        } else {
                            a.materials.warning =
                                Some("资料读取失败或版本变化，请刷新后重选。".into());
                        }
                        cx.notify();
                    });
                })
                .detach();
            } else {
                self.materials.warning = Some("该材料已不可见。".into());
            }
        }
        cx.notify();
    }
    fn discuss(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.read_denied || self.chat_input_composing(cx) {
            return;
        }
        let Some(t) = self.targets().into_iter().find(|t| t.source.id() == id) else {
            self.error = Some("当前范围不可引用该材料。".into());
            cx.notify();
            return;
        };
        self.remember();
        self.navigate(Page::Chat, w, cx);
        if self.page == Page::Chat
            && !self
                .materials
                .items
                .iter()
                .any(|item| item.target.source.id() == id)
        {
            self.toggle_material(t, cx);
        }
    }
    pub(super) fn attach_document_passage(
        &mut self,
        id: Id,
        revision: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending
            || self.read_denied
            || self.offline.is_some()
            || self.room.editing()
            || self.form.is_some()
            || self.chat_input_composing(cx)
            || self.materials.pending.is_some()
            || self.materials.open
            || self.checking_vault_permission()
            || self.parked()
            || !self.permits_material()
        {
            self.error = Some("请先核对当前会话、接收方和材料权限，再附选段。".into());
            cx.notify();
            return;
        }
        let selected = gpui_kit::base::TextSelection::selected_text(w, cx);
        let passage = self
            .targets()
            .into_iter()
            .find(|t| t.source == SearchSource::Note { id, revision })
            .zip(self.source_text(id, revision))
            .ok_or("文档已变化或不可见，请重新打开并选择原文。")
            .and_then(|(target, body)| Materials::passage(target, body, &selected));
        if let Err(reason) = passage.and_then(|p| self.materials.add_passage(p, &self.shown)) {
            self.error = Some(reason.into());
            cx.notify();
            return;
        }
        self.error = None;
        self.chat_panels.cancel_timing();
        self.remember();
        self.navigate(Page::Chat, w, cx);
        cx.notify();
    }

    pub(super) fn discuss_document(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        self.discuss(id, w, cx);
    }
    #[cfg(feature = "inbox")]
    pub(super) fn attach_inbox(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        self.discuss(id, w, cx);
    }

    pub(in crate::desk::ui) fn open_materials(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.begin_materials(w, cx) {
            self.refresh_room(w, cx);
        }
    }
    pub(in crate::desk::ui) fn show_excerpt_error(&mut self, message: &str) {
        #[cfg(target_os = "linux")]
        if let Some(g) = &mut self.materials.gallery {
            g.notice = Some(message.to_owned());
            return;
        }
        if self.materials.open {
            self.materials.warning = Some(message.to_owned());
        } else {
            self.error = Some(message.to_owned());
        }
    }
    // Just looking at an image does not need the work or inbox inventories.
    fn begin_materials(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.sending || self.read_denied {
            return false;
        }
        self.chat_panels.cancel_timing();
        self.materials.open = true;
        self.materials.raw_preview = None;
        self.materials.filter = "";
        self.materials.preview = None;
        self.close_chat_popovers(w);
        w.focus(&self.focus, cx);
        cx.notify();
        true
    }
    pub(super) fn close_context_sheet(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        {
            self.materials.gallery = None;
            self.materials.browser = None;
        }
        self.materials.open = false;
        self.materials.pending = None;
        self.materials.preview = None;
        self.workspace_open = false;
        if self.page == Page::Chat {
            self.input.update(cx, |s, cx| s.focus(w, cx));
        } else {
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }
    pub(super) fn add_material_button(
        &self,
        id: &'static str,
        long: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        control(id)
            .aria_label("添加本轮上下文")
            .px_1()
            .child(icon(Icon::Plus, colors().subtle))
            .when(long, |b| b.child("添加材料"))
            .tooltip(|w, cx| {
                gpui_kit::component::tooltip::Tooltip::new("添加本轮上下文    @").build(w, cx)
            })
            .on_click(cx.listener(|a, _, w, cx| a.open_materials(w, cx)))
    }
    pub(super) fn material_strip(
        &self,
        short: bool,
        budget: Option<MaterialBudget>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut list = column()
            .id("attached-materials")
            .overflow_y_scroll()
            .gap_1()
            .flex_1()
            .max_h(px(if short { 34. } else { 74. }));
        #[cfg(target_os = "linux")]
        {
            list = self.file_rows(list, false, cx);
        }
        for m in &self.materials.items {
            let id = m.target.source.id();
            let label = if self.stale_passage(m) {
                "选段已失效 · 请移除后重新核对".into()
            } else if self.materials.passages.contains_key(&id) {
                format!("选段 · {}", crate::reading::plain(&m.target.title))
            } else {
                m.strip_label()
            };
            list = list.child(
                row()
                    .gap_1()
                    .flex_none()
                    .child(
                        control(format!("preview-{id}"))
                            .min_w_0()
                            .flex_1()
                            .justify_start()
                            .child(icon(m.target.source.label().1, colors().accent))
                            .child(div().truncate().child(label))
                            .on_click(cx.listener(move |a, _, w, cx| {
                                a.open_materials(w, cx);
                                a.materials.preview = Some(id);
                                if a.materials.passages.contains_key(&id) {
                                    a.materials.raw_preview = Some(id);
                                }
                            })),
                    )
                    .child(
                        control(format!("detach-{id}"))
                            .aria_label("移除材料")
                            .child(icon(Icon::Close, colors().subtle))
                            .on_click(cx.listener(move |a, _, _, cx| {
                                if !a.sending {
                                    a.materials.remove(id);
                                    if a.error.as_deref() == Some(CHANGED_PASSAGE)
                                        && a.passage_warning().is_none()
                                    {
                                        a.error = None;
                                    }
                                    a.materials
                                        .reconcile_limit(&a.input.read(cx).value(), &mut a.error);
                                    a.chat_panels.cancel_timing();
                                    cx.notify();
                                }
                            })),
                    ),
            );
        }
        row()
            .flex_none()
            .gap_1()
            .child(list)
            .children(budget.map(MaterialBudget::indicator))
    }
    // Only change how the frozen excerpt is shown. Neither the selected
    // revision nor its exact outgoing bytes depend on this switch.
    fn material_read_mode(&self, id: Id, cx: &mut Context<Self>) -> Stateful<Div> {
        let raw = self.materials.raw_preview == Some(id);
        control("material-read-mode")
            .px_1()
            .flex_none()
            .text_color(rgb(colors().info))
            .child(if raw { "阅读排版" } else { "核对原文" })
            .on_click(cx.listener(move |app, _, _, cx| {
                if app.materials.open && app.materials.preview == Some(id) {
                    app.materials.raw_preview = (!raw).then_some(id);
                    cx.notify();
                }
            }))
    }

    pub(super) fn context_sheet(
        &self,
        body: Div,
        width: f32,
        height: f32,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        #[cfg(target_os = "linux")]
        if let Some(gallery) = self.materials.gallery.as_ref() {
            return self.delivery_sheet(gallery, body, width, height, _window.scale_factor(), cx);
        }
        let mut shell = dialog_surface("context-sheet")
            .w(px(430f32.min(width - 32.)))
            .max_h(px(height - 32.))
            .p(px(18.))
            .gap(px(12.))
            .child(
                row()
                    .flex_none()
                    .child(
                        title(if self.workspace_open {
                            "工作区"
                        } else {
                            "添加本轮上下文"
                        })
                        .flex_1(),
                    )
                    .child(
                        control("context-close")
                            .aria_label("关闭")
                            .child(icon(Icon::Close, colors().muted))
                            .on_click(cx.listener(|a, _, w, cx| a.close_context_sheet(w, cx))),
                    ),
            );
        if self.workspace_open {
            let desk = &self.shown;
            let workspace = desk
                .scopes
                .iter()
                .find(|s| s.id == desk.view.cursor.root)
                .map_or("当前工作区", |s| s.name.as_str());
            let role = if desk.is_owner() && desk.session_id().is_none() {
                "本机库主"
            } else if desk.is_owner() {
                "库主"
            } else if desk.can_write_work() {
                "可编辑工作"
            } else {
                "只读工作"
            };
            let option = |id: &'static str, kind, label: &str, note: String| {
                control(id)
                    .w_full()
                    .h(px(46.))
                    .gap_2()
                    .child(icon(kind, colors().subtle))
                    .child(label.to_owned())
                    .child(div().flex_1())
                    .child(caption(note).truncate().max_w(px(164.)))
                    .child(icon(Icon::Right, colors().muted))
            };
            let choices = column()
                .id("workspace-options")
                .min_h_0()
                .overflow_y_scroll()
                .gap_1()
                .child(
                    option(
                        "workspace-scope",
                        Icon::Scope,
                        "切换范围",
                        desk.scope_label().to_string(),
                    )
                    .on_click(cx.listener(|a, _, w, cx| {
                        a.close_context_sheet(w, cx);
                        a.open_scopes(w, cx);
                    })),
                )
                .child(
                    option(
                        "workspace-library",
                        Icon::Folder,
                        "目录与资料",
                        "Ctrl S".into(),
                    )
                    .on_click(cx.listener(|a, _, w, cx| {
                        a.close_context_sheet(w, cx);
                        a.manage_scopes(w, cx);
                    })),
                );
            #[cfg(feature = "inbox")]
            let choices = choices.child(
                option(
                    "workspace-sources",
                    Icon::Inbox,
                    "数据源管理",
                    "来源与收件".into(),
                )
                .on_click(cx.listener(|a, _, w, cx| {
                    a.close_context_sheet(w, cx);
                    a.open_sources(w, cx);
                })),
            );
            #[cfg(all(feature = "team", target_os = "linux"))]
            let choices = choices.child(
                option(
                    "workspace-members",
                    Icon::Lock,
                    "成员与权限",
                    "本库授权".into(),
                )
                .on_click(cx.listener(|a, _, w, cx| {
                    a.close_context_sheet(w, cx);
                    a.open_member_settings(w, cx);
                })),
            );
            shell = shell
                .child(
                    row()
                        .gap_2()
                        .child(icon(Icon::Scope, colors().accent))
                        .child(
                            column()
                                .flex_1()
                                .min_w_0()
                                .child(div().truncate().child(workspace.to_owned()))
                                .child(
                                    caption(format!("{} · {role}", desk.user_name())).truncate(),
                                ),
                        ),
                )
                .child(chat::rule())
                .child(choices);
        } else {
            let m = &self.materials;
            let recipient = if self.shown.agent_name() == "local" {
                "本机记录".to_owned()
            } else if let Some(project) = self.shown.agent_project() {
                format!("{} · 本机项目", chat::agent_label(project.agent()))
            } else {
                format!(
                    "{} · {}",
                    chat::agent_label(self.shown.agent_name()),
                    self.shown.active_model().map(|x| x.0).unwrap_or("默认模型")
                )
            };
            // Keep tabs and the confirmation button stationary when switching from
            // many work items to a short list of documents or an empty selection.
            let mut list = column()
                .id(format!("available-materials-{}", m.filter))
                .overflow_y_scroll()
                .min_h_0()
                .h(px((height - 245.).clamp(72., 495.)));
            let mut options = self.targets();
            if self.shown.agent_project().is_some() {
                let wanted = (112. + (options.len() + m.count()) as f32 * 39.).min(495.);
                list = list.h(px((height - 267.).clamp(72., wanted)));
            }
            let mut filters = row().flex_none().gap_1();
            for label in [
                "",
                "工作",
                "资料",
                #[cfg(feature = "inbox")]
                "收件",
                "已选",
            ] {
                let n = if label == "已选" {
                    m.count()
                } else {
                    let n = options
                        .iter()
                        .filter(|t| label.is_empty() || t.source.label().0 == label)
                        .count();
                    if label.is_empty() {
                        n + (m.count() - m.items.len())
                    } else {
                        n
                    }
                };
                filters = filters.child(
                    control(format!("material-filter-{label}"))
                        .px(px(7.))
                        .text_size(px(12.))
                        .when(m.filter == label, |b| {
                            b.bg(rgb(colors().select)).text_color(rgb(colors().accent))
                        })
                        .child(format!(
                            "{} {n}",
                            if label.is_empty() { "全部" } else { label }
                        ))
                        .when(m.pending.is_some(), |t| t.opacity(0.55))
                        .on_click(cx.listener(move |a, _, _w, cx| {
                            // A directory or picker callback owns the current tab while
                            // pending. Do not allow it to reopen over a different tab.
                            if a.materials.pending.is_some() {
                                return;
                            }
                            #[cfg(target_os = "linux")]
                            if a.back_from_files(_w, cx) && a.materials.browser.is_some() {
                                return; // finish ongoing input composition first
                            }
                            a.materials.filter = label;
                            a.materials.preview = None;
                            cx.notify();
                        })),
                );
            }
            if m.filter == "已选" {
                options = m.items.iter().map(|m| m.target.clone()).collect();
            } else if !m.filter.is_empty() {
                options.retain(|t| t.source.label().0 == m.filter);
            }
            #[cfg(target_os = "linux")]
            let preview = self
                .file_preview(width, height, cx)
                .or_else(|| self.project_browser(height, cx));
            #[cfg(not(target_os = "linux"))]
            let preview: Option<Div> = None;
            if let Some(body) = preview {
                list = list
                    .h_auto()
                    .max_h(px((height - 245.).clamp(72., 495.)))
                    .child(body);
            } else if let Some(item) = m
                .items
                .iter()
                .find(|m| Some(m.target.source.id()) == self.materials.preview)
            {
                let id = item.target.source.id();
                if self.stale_passage(item) {
                    list = list.child(caption(CHANGED_PASSAGE).text_color(rgb(colors().amber)));
                } else {
                    if m.passages.contains_key(&id) {
                        list = list.child(caption("文档选段 · 仅附所选文字和标题").flex_none());
                    }
                    let marked = crate::reading::has_markup(&item.target.title)
                        || crate::reading::has_markup(&item.excerpt);
                    if marked {
                        list = list.child(row().flex_none().child(self.material_read_mode(id, cx)));
                    }
                    if marked && m.raw_preview != Some(id) {
                        list = list
                            .child(
                                crate::components::title_inline(&item.target.title)
                                    .flex_none()
                                    .whitespace_normal(),
                            )
                            .child(
                                crate::reading::compact("material-excerpt", &item.excerpt)
                                    .flex_none(),
                            );
                    } else {
                        list = list
                            .child(title(&item.target.title).flex_none().whitespace_normal())
                            .child(
                                caption(&item.excerpt)
                                    .flex_none()
                                    .whitespace_normal()
                                    .line_height(px(21.)),
                            );
                    }
                }
                list = list.child(button("preview-back", "返回材料列表").on_click(cx.listener(
                    |a, _, _, cx| {
                        a.materials.preview = None;
                        cx.notify();
                    },
                )));
            } else {
                #[cfg(target_os = "linux")]
                {
                    list = self.file_rows(list.children(self.file_buttons(cx)), true, cx);
                }
                let mut old = "";
                for t in options.iter() {
                    let (group, glyph) = t.source.label();
                    if group != old {
                        old = group;
                        list = list.child(caption(group).py_2().flex_none());
                    }
                    let selected = m
                        .items
                        .iter()
                        .any(|it| it.target.source.id() == t.source.id());
                    let target = t.clone();
                    list = list.child(
                        control(format!("choose-material-{}", t.source.id()))
                            .h(px(37.))
                            .flex_none()
                            .gap_2()
                            .child(icon(glyph, colors().subtle))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(crate::reading::inline(&t.title)),
                            )
                            .when(selected, |b| {
                                b.bg(rgb(colors().select)).child(caption("已添加"))
                            })
                            .child(icon(
                                if selected { Icon::Check } else { Icon::Plus },
                                if selected {
                                    colors().accent
                                } else {
                                    colors().muted
                                },
                            ))
                            .on_click(cx.listener(move |a, _, _, cx| {
                                a.toggle_material(target.clone(), cx)
                            })),
                    );
                }
                if options.is_empty()
                    && (!matches!(m.filter, "" | "已选") || m.count() == m.items.len())
                {
                    list = list.child(caption(if m.filter == "已选" {
                        "还未添加材料"
                    } else {
                        "当前范围没有此类可用材料"
                    }));
                }
            }
            shell = shell
                .child(
                    column()
                        .flex_none()
                        .child(
                            caption(format!("接收方 · {recipient}　 已选 {} 项", m.count()))
                                .whitespace_normal()
                                .line_height(px(19.)),
                        )
                        .children(self.shown.agent_project().map(|project| {
                            let path = project.path().display().to_string();
                            caption(path.clone())
                                .truncate()
                                .line_height(px(19.))
                                .id("attach-project-path")
                                .tooltip(move |w, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(path.clone())
                                        .build(w, cx)
                                })
                        })),
                )
                .child(filters)
                .child(list)
                .child(chat::rule())
                .child(
                    row()
                        .gap_2()
                        .flex_none()
                        .child(
                            caption(if m.pending.is_some() {
                                "正在读取资料…"
                            } else {
                                m.warning
                                    .as_deref()
                                    .unwrap_or("仅本轮使用，点已附材料可核对节选")
                            })
                            .flex_1()
                            .whitespace_normal(),
                        )
                        .child(
                            primary_button(
                                "finish-materials",
                                if m.recipient
                                    .as_ref()
                                    .is_some_and(|r| r != &Recipient::current(&self.shown))
                                {
                                    "确认接收方"
                                } else if m.warning.is_some() && m.is_empty() {
                                    "返回"
                                } else {
                                    "完成"
                                },
                            )
                            .on_click(cx.listener(|a, _, w, cx| {
                                if a.materials.pending.is_none() {
                                    a.materials.recipient = (!a.materials.is_empty())
                                        .then(|| Recipient::current(&a.shown));
                                    a.error = None;
                                    a.close_context_sheet(w, cx);
                                }
                            })),
                        ),
                );
        }
        window_content()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|a, e: &gpui_kit::KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    #[cfg(target_os = "linux")]
                    if a.back_from_files(w, cx) {
                        return;
                    }
                    a.close_context_sheet(w, cx)
                }
            }))
            .child(self.header(width, cx))
            .child(body)
            .children(crate::components::backdrop::layer(true))
            .child(Self::dismissible(shell, cx, Self::close_context_sheet))
    }
}

// The inventory label budget can end before the authorized text does.
// Derive the same bounded title for a hit and its reviewed selection.
pub(super) fn note_title(id: Id, title: Option<&str>, body: Option<&str>) -> String {
    fn from_text(text: &str) -> Option<String> {
        let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
        let title: String = line
            .trim_start_matches('#')
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(60)
            .collect();
        (!title.is_empty()).then_some(title)
    }
    title
        .map(str::to_owned)
        .or_else(|| body.and_then(from_text))
        .unwrap_or_else(|| format!("资料 · {:.8}", id.to_string()))
}

/// Rebuild only selected material. The chat editor and search own separate
/// selections. Search can use a narrower excerpt and cannot inherit attachments.
pub(super) fn citations(
    desk: &Desk,
    query: &str,
    selections: &[SearchSource],
) -> anyhow::Result<Vec<Material>> {
    use anyhow::{Context as _, ensure};
    let env = desk.environment()?;
    let query = crate::search::Query::new(query);
    let mut result = Vec::with_capacity(selections.len());
    for &source in selections {
        let id = source.id();
        let (title, excerpt) = match source {
            SearchSource::Work { rev, .. } => {
                let row = desk
                    .view
                    .rows
                    .iter()
                    .find(|r| {
                        r.item.id == id
                            && r.item.home == desk.scope
                            && !r.item.inbox
                            && r.item.rev == rev
                    })
                    .context("工作已变化")?;
                (row.item.title.clone(), work_summary(row))
            }
            SearchSource::Note { revision, .. } => {
                ensure!(
                    env.resources
                        .iter()
                        .any(|r| r.id == id && r.home == desk.scope && r.revision == revision),
                    "资料已变化"
                );
                let text = desk.read_resource(id, revision)?;
                let title = note_title(id, env.labels.get(&id).map(String::as_str), Some(&text));
                (title, query.selection(&text))
            }
            #[cfg(feature = "inbox")]
            SearchSource::Inbox { rev, .. } => {
                let entry = env
                    .items
                    .iter()
                    .find(|v| v.id == id && v.home == desk.scope && v.rev == rev && v.inbox)
                    .context("收件已变化")?;
                (entry.title.clone(), String::new())
            }
        };
        result.push(Material {
            target: Target { source, title },
            excerpt,
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_cached_titles_use_only_readable_text() {
        let id = Id::from_u128(42);
        let text = Some("\n # 超出缓存的标题 \n 不相关正文");
        assert_eq!(note_title(id, Some("当前标题"), text), "当前标题");
        assert_eq!(note_title(id, None, text), "超出缓存的标题");
        assert_eq!(note_title(id, None, None), "资料 · 00000000");
    }

    #[test]
    fn search_quotes_the_match_without_the_unrelated_prefix_or_tail() {
        let sample = format!(
            "未选开头{}命中🟩{}未选结尾",
            "前".repeat(100),
            "后".repeat(250)
        );
        let hit = crate::search::Query::new("请问命中在哪里？").selection(&sample);
        assert!(hit.contains("命中🟩"));
        assert!(hit.chars().count() <= 202 && !hit.contains("未选"));
    }

    #[test]
    fn material_review_keeps_original_markup_in_the_selected_excerpt_and_payload() {
        let target = Target {
            source: SearchSource::Note {
                id: Id::from_u128(4),
                revision: Id::from_u128(6),
            },
            title: "**审阅**".into(),
        };
        let mut materials = Materials::default();
        let text = "### 版本\n- [文稿](file:///private)\n- `/done`";
        materials.add(target, text, &crate::desk::tests::desk());
        assert_eq!(materials.items[0].strip_label(), "资料 · 审阅");
        assert_eq!(
            compose("核对", &materials.items).unwrap(),
            format!("核对\n\n【资料 · **审阅**】\n{text}")
        );
    }

    #[test]
    fn material_budget_matches_composition_at_the_utf8_boundary_and_after_removal() {
        let mut materials = Materials::default();
        let desk = crate::desk::tests::desk();
        for id in [1, 2] {
            materials.add(
                Target {
                    source: SearchSource::Work {
                        id: Id::from_u128(id),
                        rev: 3,
                    },
                    title: format!("**校对 {id}**"),
                },
                &"文📝".repeat(300),
                &desk,
            );
        }
        let base = "  你好！\n";
        let body = compose(base, &materials.items).unwrap();
        assert_eq!(body.matches("…（节选）").count(), 2);
        let mut line = format!("{base}{}", " ".repeat(4096 - body.len()));
        let exact = materials.budget(&line).unwrap();
        assert_eq!(exact.0, 4096);
        assert_eq!(exact.reason(), None);
        assert_eq!(compose(&line, &materials.items).unwrap().len(), exact.0);
        line.push('x');
        let over = materials.budget(&line).unwrap();
        assert_eq!(over.0, 4097);
        assert_eq!(
            over.reason().unwrap(),
            compose(&line, &materials.items).unwrap_err()
        );
        let mut warning = over.reason().map(str::to_owned);
        materials.reconcile_limit(&line, &mut warning);
        assert!(warning.is_some());
        let mut unrelated = Some("权限发生变化".to_string());
        materials.reconcile_limit(base, &mut unrelated);
        assert!(unrelated.is_some());
        let mut typed = warning.clone();
        materials.reconcile_limit(base, &mut typed);
        assert!(typed.is_none());
        materials.remove(Id::from_u128(2));
        materials.reconcile_limit(&line, &mut warning);
        assert!(warning.is_none());
        let reduced = materials.budget(&line).unwrap();
        assert_eq!(reduced.reason(), None);
        assert_eq!(reduced.0, compose(&line, &materials.items).unwrap().len());
        materials.remove(Id::from_u128(1));
        assert!(materials.budget(&line).is_none());
    }

    #[test]
    fn material_budget_skips_plain_notes_empty_drafts_and_command_pickers() {
        let mut materials = Materials::default();
        let long_note = "原文".repeat(1000);
        assert!(materials.budget(&long_note).is_none());
        assert_eq!(compose(&long_note, &[]).unwrap(), long_note);
        materials.add(
            Target {
                source: SearchSource::Note {
                    id: Id::from_u128(1),
                    revision: Id::from_u128(2),
                },
                title: "笔记".into(),
            },
            "材料",
            &crate::desk::tests::desk(),
        );
        for text in ["", "  \n", " /attach", "/model", "/ask --focus 问题"] {
            assert!(materials.budget(text).is_none());
            assert!(compose(text, &materials.items).is_err());
        }
        assert!(materials.budget(&long_note).unwrap().reason().is_some());
    }

    fn passage_target() -> Target {
        Target {
            source: SearchSource::Note {
                id: Id::from_u128(7),
                revision: Id::from_u128(8),
            },
            title: "项目笔记".into(),
        }
    }

    #[test]
    fn document_passage_preserves_only_selected_utf8_and_rechecks_revision() {
        let desk = crate::desk::tests::desk();
        let mut m = Materials::default();
        let selected = format!("  **保留缩进**\n{}  ", "资料🌙".repeat(125));
        let body = format!("{}\n{selected}\n不附尾部", "开头".repeat(300));
        let target = passage_target();
        let id = target.source.id();
        let revision = Id::from_u128(8);
        m.add(target.clone(), &body, &desk);
        let passage = Materials::passage(target.clone(), &body, &selected).unwrap();
        m.add_passage(passage, &desk).unwrap();
        assert_eq!(m.count(), 1);
        let payload = compose("讨论", &m.items).unwrap();
        assert_eq!(payload, format!("讨论\n\n【资料 · 项目笔记】\n{selected}"));
        assert_eq!(m.budget("讨论").unwrap().0, payload.len());
        m.park();
        let item = &m.items[0];
        assert!(m.passage_matches(item, Some(revision), Some(&body)));
        assert!(m.passage_matches(item, Some(revision), None));
        assert!(!m.passage_matches(item, None, Some(&body)));
        assert!(!m.passage_matches(item, Some(Id::from_u128(9)), Some(&body)));
        assert!(!m.passage_matches(item, Some(revision), Some("已改变")));
        m.remove(id);
        assert!(m.passages.is_empty() && m.recipient.is_none() && m.is_empty());
    }

    #[test]
    fn invalid_selection_or_changed_recipient_cannot_replace_existing_material() {
        let desk = crate::desk::tests::desk();
        let target = passage_target();
        let mut m = Materials::default();
        m.add(target.clone(), "原有材料", &desk);
        for selected in ["", "  ", "未出现", "含\0空字符", &"文".repeat(1360)] {
            assert!(Materials::passage(target.clone(), "正文", selected).is_err());
        }
        let long = "文".repeat(1360);
        assert!(Materials::passage(target.clone(), &long, &long).is_err());
        let part = Materials::passage(target, "正文内容", "正文").unwrap();
        m.recipient.as_mut().unwrap().chat = Id::new_v4();
        assert!(m.add_passage(part, &desk).is_err());
        assert_eq!(m.items[0].excerpt, "原有材料");
        assert!(m.passages.is_empty());
    }

    #[test]
    fn explicit_references_never_expand_into_commands() {
        let t = Target {
            source: SearchSource::Work {
                id: Id::new_v4(),
                rev: 1,
            },
            title: "核对".into(),
        };
        let items = [Material {
            target: t,
            excerpt: excerpt(&"中".repeat(500)),
        }];
        assert!(compose("  /done", &items).is_err());
        assert!(
            compose("问题", &items)
                .unwrap()
                .starts_with("问题\n\n【工作 · 核对】")
        );
        assert!(compose(&"x".repeat(4000), &items).is_err());
        assert_eq!(compose("/done", &[]).unwrap(), "/done");
    }
}
