//! Local message review lives above the current page. Only an explicit new
//! receipt writes its title to the workspace. Source material, reply drafts
//! and the review dialog never call an external service.
use super::*;
use anyhow::{Context as _, Result, ensure};
use gpui_kit::component::input::Textarea;
use store::{Evidence, Inventory, Letter};

const EXAMPLE_TITLE: &str = "放映场地调整至二号厅 · 示例";

#[derive(Default)]
pub(in crate::desk) struct MailState {
    sheet: Option<Sheet>,
    pub(super) reading: bool,
    pub(super) index: Inventory,
    error: Option<String>,
    pending: Option<Import>,
    pub(super) next: Option<usize>,
    pub(super) receipt: Option<(Id, InboxAction)>,
}

struct Import {
    seen: Observation,
    cursor: Cursor,
    title: String,
    sources: Vec<Evidence>,
    receipt: Option<ImportReceipt>,
}

#[derive(Clone, Copy)]
struct ImportReceipt {
    work: Id,
    token: Pending,
    confirmed: bool,
}

enum Sheet {
    Sources,
    Discard(Pending),
    Example,
    Evidence(Id),
    Change(Id),
    Edit(Box<Draft>),
}

#[derive(Clone, Copy)]
enum Action {
    Reply(Id),
    Append(Id),
    Import,
}

impl Action {
    fn target(self) -> Option<Id> {
        match self {
            Self::Reply(id) | Self::Append(id) => Some(id),
            Self::Import => None,
        }
    }
}

struct Draft {
    action: Action,
    seen: Observation,
    original: Letter,
    raw: Option<String>,
    address: Entity<InputState>,
    subject: Entity<InputState>,
    body: Entity<TextareaState>,
    origin: Origin,
    reported: bool,
}

impl Draft {
    fn value(&self, cx: &App) -> Letter {
        Letter {
            address: self.address.read(cx).value().to_string(),
            subject: self.subject.read(cx).value().to_string(),
            body: self.body.read(cx).value().to_string(),
        }
    }
    fn composing(&self, cx: &App) -> bool {
        self.address.read(cx).is_composing()
            || self.subject.read(cx).is_composing()
            || self.body.read(cx).is_composing()
    }
}

impl MailState {
    pub(in crate::desk) fn open(&self) -> bool {
        self.sheet.is_some()
    }
    pub(in crate::desk) fn dirty(&self, cx: &App) -> bool {
        self.has_import()
            || matches!(&self.sheet,Some(Sheet::Edit(draft)) if draft.composing(cx) || draft.value(cx) != draft.original)
    }
    pub(in crate::desk::ui) fn load(desk: &Desk, env: &Environment) -> (Vec<usize>, Inventory) {
        let indices = inbox_indices(env, desk.scope);
        let sources = Inventory::read(desk, env, &indices);
        (indices, sources)
    }
    pub(super) fn has_import(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|job| job.receipt.is_some())
    }

    pub(in crate::desk) fn observe_import(
        &mut self,
        desk: &Desk,
        issued: Option<(Id, Pending)>,
        acknowledged: Option<mcbtodo_client::RequestId>,
    ) {
        let Some(job) = &mut self.pending else { return };
        if !job.seen.same_scope(desk) {
            return;
        }
        if let Some((work, token)) = issued
            && job.receipt.is_none()
        {
            job.receipt = Some(ImportReceipt {
                work,
                token,
                confirmed: false,
            });
            self.sheet = None;
            self.error = None;
        }
        if let Some(receipt) = &mut job.receipt
            && acknowledged == Some(receipt.token.id())
        {
            receipt.confirmed = true;
        }
    }
}

// A title can be duplicated or renamed, and other writers may advance the cursor
// before the first successful refresh. Only the SDK's reserved UUID is eligible.
fn created_id(job: &Import, env: &Environment, desk: &Desk) -> Option<Id> {
    let receipt = job.receipt?;
    if !receipt.confirmed
        || !job.seen.same_scope(desk)
        || env.cursor != desk.view.cursor
        || env.cursor.seq <= job.cursor.seq
    {
        return None;
    }
    env.items
        .iter()
        .find(|item| item.id == receipt.work && item.inbox && item.home == desk.scope)
        .map(|item| item.id)
}

impl Workbench {
    pub(in crate::desk) fn inbox_reference(&self, id: Id) -> Option<String> {
        let (_, item) = self.inbox_entries().find(|(_, r)| r.id == id)?;
        if self.mail.index.failed.contains(&id) {
            return None;
        }
        let mut result = item.title.clone();
        for source in self.mail.index.sources(id) {
            let grade = if source.reported {
                "转述，未核实"
            } else {
                "原文"
            };
            let label = if source.example {
                "本地示例"
            } else {
                source.origin.label()
            };
            result.push_str(&format!(
                "\n\n〔{label} · {} · {grade}〕\n{}",
                source.author, source.text
            ));
        }
        Some(result)
    }

    pub(in crate::desk::ui) fn update_inbox(&mut self, sources: Inventory) {
        self.mail.index = sources;
        self.attach_import();
        if !self.has_inbox_panel() {
            return;
        }
        if let Some(at) = self.mail.next.take() {
            self.mail.reading = false;
            self.focus_inbox_at(at);
        } else if self.nav.inbox_focus.is_none() && self.nav.inbox_target().is_none() {
            self.focus_inbox_at(0);
        }
    }

    fn focus_inbox_at(&mut self, at: usize) {
        let ids = self.queue();
        let at = at.min(ids.len().saturating_sub(1));
        self.nav.inbox_focus = ids.get(at).copied();
        if self.nav.inbox_focus.is_some() {
            self.nav
                .inbox_list
                .scroll_to_item(at, ScrollStrategy::Nearest);
        }
    }

    fn attach_import(&mut self) {
        let Some(job) = &self.mail.pending else {
            return;
        };
        if !job.seen.same_scope(&self.shown)
            || !job.receipt.is_some_and(|r| r.confirmed)
            || self.lost_access()
        {
            return;
        }
        if let Some(env) = self.room.visible_env(&self.shown)
            && let Some(id) = created_id(job, env, &self.shown)
            && self
                .mail
                .index
                .attach(&self.shown, id, &job.sources)
                .is_ok()
        {
            self.mail.pending = None;
            self.mail.error = None;
            self.focus_receipt(id);
            self.notice = Some("已记入收件箱，原始来源仅保存在本机。".into());
        } else {
            // Keep the exact target and the excerpts. A retry is a local write only.
            self.error =
                Some("收件标题已写入。请在原范围的数据源管理中核对原文，勿重复提交。".into());
        }
    }

    fn focus_receipt(&mut self, id: Id) {
        if !self.has_inbox_panel() {
            return;
        }
        self.nav.origin = None;
        self.nav.query.clear();
        self.nav.inbox_focus = Some(id);
        self.mail.reading = true;
        if let Some(n) = self.room.inbox.iter().position(|&i| {
            self.room
                .visible_env(&self.shown)
                .is_some_and(|e| e.items[i].id == id)
        }) {
            self.nav
                .inbox_list
                .scroll_to_item(n, ScrollStrategy::Nearest);
        }
    }

    pub(in crate::desk::ui) fn open_sources(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some()
            || self.sending
            || self.room.editing()
            || self.lost_access()
            || self.shown.confirm
        {
            self.notice = Some("请先完成当前编辑或确认。".into());
            cx.notify();
            return;
        }
        self.open_sheet(Sheet::Sources, w, cx);
        self.refresh_room(w, cx);
    }

    pub(in crate::desk::ui) fn sources_button(
        &self,
        _width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        control("sources")
            .aria_label("按来源筛选与管理数据源")
            .child(self.nav.origin.map_or("全部收件", Origin::label))
            .child(icon(Icon::Down, colors().subtle))
            .on_click(cx.listener(|a, _, w, cx| a.open_sources(w, cx)))
    }

    pub(super) fn import_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        button("import-original", "导入原文")
            .px_1()
            .flex_1()
            .on_click(cx.listener(|app, _, w, cx| {
                if app.inbox_ready() && !app.mail.has_import() {
                    app.start_letter(Action::Import, w, cx);
                }
            }))
    }

    fn open_sheet(&mut self, sheet: Sheet, w: &mut Window, cx: &mut Context<Self>) {
        self.mail.sheet = Some(sheet);
        self.mail.error = None;
        self.error = None;
        w.focus(&self.focus, cx);
        cx.notify()
    }

    fn close_mail(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        self.mail.error = None;
        self.mail.sheet = None;
        if !self.mail.has_import() {
            self.mail.pending = None;
        }
        w.focus(&self.focus, cx);
        cx.notify()
    }

    pub(super) fn view_evidence(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.mail_item(id).is_some() {
            self.open_sheet(Sheet::Evidence(id), w, cx)
        }
    }

    pub(super) fn add_evidence(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        self.start_letter(Action::Append(id), w, cx)
    }

    // Read only a currently selected, visible receipt or the exact work that
    // replaced it. A title match, nearby selection or stale cache never grants access.
    fn mail_item(&self, id: Id) -> Option<&WorkItem> {
        if self.lost_access() || self.room.visible_env(&self.shown).is_none() {
            return None;
        }
        if self.has_inbox_panel() {
            return self.inbox_selection().filter(|item| item.id == id);
        }
        self.selected().map(|r| &r.item).filter(|i| {
            i.id == id
                && !i.inbox
                && (self.mail.index.has_reply(id) || !self.mail.index.sources(id).is_empty())
        })
    }

    pub(in crate::desk::ui) fn filed_mail_controls(
        &self,
        id: Id,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.mail_item(id)?.inbox {
            return None;
        }
        let mut actions = row().flex_none().gap_1().flex_wrap();
        if !self.mail.index.sources(id).is_empty() {
            actions = actions.child(
                control("filed-source")
                    .child(icon(Icon::File, colors().muted))
                    .child("原始来源")
                    .on_click(cx.listener(move |app, _, w, cx| app.view_evidence(id, w, cx))),
            );
        }
        if self.mail.index.has_reply(id) {
            actions = actions.child(
                control("filed-draft")
                    .child(icon(Icon::Edit, colors().muted))
                    .child("继续草稿")
                    .on_click(cx.listener(move |app, _, w, cx| app.edit_reply(id, w, cx))),
            );
        }
        Some(actions)
    }

    pub(super) fn draft_change(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.inbox_ready() && self.inbox_selected(id) {
            self.open_sheet(Sheet::Change(id), w, cx);
        }
    }

    fn changes(&self, id: Id, cx: &mut Context<Self>) -> Div {
        let Some(message) = self.mail_item(id) else {
            return column().child(caption("请先重新核对所选收件。"));
        };
        let description =
            "选择一项工作，再编辑并核对变更。点保存前不会修改工作。按 Alt + ← 返回这条收件。";
        let mut content = column()
            .flex_none()
            .gap_2()
            .child(
                text_line()
                    .child(crate::reading::inline(&message.title))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(caption(description).line_height(px(20.)));
        if self
            .mail
            .index
            .sources(id)
            .iter()
            .any(|entry| entry.reported)
        {
            content = content.child(
                caption("包含转述，核实前请勿据此调整日程。").text_color(rgb(colors().amber)),
            );
        }
        let seen = Observation::capture(&self.shown);
        for work in self
            .shown
            .view
            .rows
            .iter()
            .filter(|r| !r.item.inbox && r.item.status.is_active())
        {
            let target = work.item.id;
            let mut line = row()
                .flex_none()
                .min_h(px(42.))
                .gap_1()
                .border_t_1()
                .border_color(rgb(colors().rule))
                .child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .child(crate::reading::inline(&work.item.title)),
                        )
                        .child(caption(short_code(target)).text_size(px(11.))),
                );
            for (label, task) in [
                ("改名", Task::Rename),
                ("截止", Task::Due),
                ("排期", Task::Schedule),
            ] {
                let seen = seen.clone();
                line = line.child(
                    control(format!("change-{target}-{label}"))
                        .px_2()
                        .text_size(px(12.))
                        .child(label)
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if !app.inbox_ready()
                                || !app.inbox_selected(id)
                                || seen != Observation::capture(&app.shown)
                            {
                                app.mail.error = Some("收件或工作已变化，请重新核对。".into());
                                cx.notify();
                                return;
                            }
                            app.close_mail(w, cx);
                            app.inspect_visible_work(target, w, cx);
                            if app.shown.focus == Some(target) && !app.nav.in_inbox() {
                                app.perform(task, w, cx);
                            }
                        })),
                );
            }
            content = content.child(line);
        }
        content
    }

    fn filter_source(&mut self, origin: Option<Origin>, w: &mut Window, cx: &mut Context<Self>) {
        let original = self.inbox_selection().map(|item| item.id);
        self.close_mail(w, cx);
        self.open_inbox(None, w, cx);
        if !self.has_inbox_panel() {
            return;
        }
        self.nav.origin = origin;
        let ids = self.queue();
        let at = ids.iter().position(|&id| Some(id) == original).unwrap_or(0);
        self.nav.inbox_focus = ids.get(at).copied();
        self.nav
            .inbox_list
            .scroll_to_item(at, ScrollStrategy::Nearest);
        cx.notify();
    }

    pub(super) fn edit_reply(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        self.start_letter(Action::Reply(id), w, cx);
    }

    fn start_letter(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.lost_access() {
            return;
        }
        let mut value = Letter::default();
        let mut raw = None;
        if let Some(id) = action.target() {
            let Some(item) = self.mail_item(id) else {
                return;
            };
            value.subject = item.title.clone();
            if matches!(action, Action::Reply(_)) {
                match store::read_reply(&self.shown, id) {
                    Ok(Some((saved, bytes))) => {
                        value = saved;
                        raw = Some(bytes)
                    }
                    Ok(None) => {
                        value.subject = format!("回复 · {}", item.title);
                        if let Some(evidence) =
                            self.mail.index.sources(id).iter().find(|e| !e.reported)
                        {
                            value.address = evidence.author.clone();
                            if evidence.example {
                                value.body="您好，场地调整通知已收到。我们会同步更新海报、入场指引和设备测试安排，开幕仍按 14:00 执行。感谢通知。".into();
                            }
                        }
                    }
                    Err(_) => {
                        self.error = Some("本机草稿读取失败，已保留原文件。".into());
                        cx.notify();
                        return;
                    }
                }
            }
        }
        let mut input = |s: &str| {
            let field = cx.new(|cx| InputState::new(w, cx));
            field.update(cx, |f, cx| f.set_value(s.to_owned(), w, cx));
            field
        };
        let address = input(&value.address);
        let subject = input(&value.subject);
        let body = cx.new(|cx| TextareaState::new(w, cx).rows(6));
        body.update(cx, |f, cx| {
            f.set_value(value.body.clone(), w, cx);
            f.set_cursor_position(end_of_input(&value.body), w, cx);
        });
        let origin = self.nav.origin.unwrap_or(Origin::Mail);
        let editor = Draft {
            action,
            seen: Observation::capture(&self.shown),
            original: value,
            raw,
            address: address.clone(),
            subject,
            body: body.clone(),
            origin,
            reported: false,
        };
        self.open_sheet(Sheet::Edit(Box::new(editor)), w, cx);
        if matches!(action, Action::Reply(_)) {
            body.update(cx, |s, cx| s.focus(w, cx));
        } else {
            address.update(cx, |s, cx| s.focus(w, cx));
        }
    }

    fn save_letter(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let Some(Sheet::Edit(draft)) = &self.mail.sheet else {
            return Ok(());
        };
        ensure!(!draft.composing(cx), "请先完成输入法组字。");
        ensure!(
            draft.seen.same_scope(&self.shown) && !self.lost_access(),
            "当前工作区或身份已变化。"
        );
        let mut letter = draft.value(cx);
        letter.subject = letter.subject.trim().into();
        letter.address = letter.address.trim().into();
        ensure!(
            !letter.body.trim().is_empty() && !letter.subject.is_empty(),
            "请填写主题和正文。"
        );
        if let Some(id) = draft.action.target() {
            ensure!(self.mail_item(id).is_some(), "原收件已变化，请重新核对。");
        }
        match draft.action {
            Action::Reply(id) => {
                store::save_reply(&self.shown, id, draft.raw.as_deref(), &letter)?;
                self.mail.index.mark_reply(id);
                self.notice = Some("已保存本机草稿，未发送。".into());
            }
            other => {
                ensure!(!letter.address.is_empty(), "请注明来源名称。");
                let citation = Evidence {
                    origin: draft.origin,
                    author: letter.address,
                    text: letter.body,
                    reported: draft.reported,
                    example: false,
                };
                if let Action::Append(id) = other {
                    self.mail.index.attach(&self.shown, id, &[citation])?;
                    self.notice = Some("已补充本机依据，工作区原文未改变。".into());
                } else {
                    return self.import_letter(letter.subject, vec![citation], w, cx);
                }
            }
        }
        self.close_mail(w, cx);
        Ok(())
    }

    fn import_letter(
        &mut self,
        title: String,
        sources: Vec<Evidence>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.shown.can_write_work()
                && self.can_write()
                && !self.sending
                && self.offline.is_none()
                && !self.shown.confirm,
            "当前范围不能写入。"
        );
        ensure!(
            !self.mail.has_import(),
            "上次导入尚未完成，请先在原范围的数据源管理中核对原文。"
        );
        let env = self
            .room
            .visible_env(&self.shown)
            .context("请等待收件箱更新。")?;
        ensure!(
            self.mail.index.failed.is_empty(),
            "本机来源读取失败，请重新核对后再导入。"
        );
        store::encode(&sources)?;
        let same = self
            .inbox_entries()
            .find(|(_, item)| {
                item.title == title
                    && sources
                        .iter()
                        .all(|s| self.mail.index.sources(item.id).contains(s))
            })
            .map(|(_, item)| item.id);
        let cursor = env.cursor.clone();
        if !self.has_inbox_panel() {
            self.open_inbox(None, w, cx);
        }
        ensure!(self.inbox_ready(), "请先打开当前范围的收件箱。");
        self.nav.origin = None;
        self.clear_search(w, cx);
        if let Some(id) = same {
            self.close_mail(w, cx);
            self.focus_receipt(id);
            self.notice = Some("已定位同一来源的收件，未重复导入。".into());
            return Ok(());
        }
        let seen = Observation::capture(&self.shown);
        self.mail.pending = Some(Import {
            seen: seen.clone(),
            cursor,
            title: title.clone(),
            sources,
            receipt: None,
        });
        self.submit(Source::Inbox(seen, InboxAction::Import(title)), w, cx);
        Ok(())
    }

    fn commit_sheet(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        self.mail.error = None;
        let result = if matches!(self.mail.sheet, Some(Sheet::Example)) {
            self.import_letter(EXAMPLE_TITLE.into(), store::example(), w, cx)
        } else {
            self.save_letter(w, cx)
        };
        if let Err(err) = result {
            self.mail.error = Some(err.to_string());
        }
        cx.notify()
    }

    fn import_receipt(&self) -> Option<ImportReceipt> {
        let job = self.mail.pending.as_ref()?;
        if self.lost_access() || !job.seen.same_scope(&self.shown) {
            return None;
        }
        job.receipt
    }

    fn recover_sources(&mut self, token: Pending, cx: &mut Context<Self>) {
        let Some(receipt) = self.import_receipt().filter(|r| r.token == token) else {
            return;
        };
        if receipt.confirmed {
            self.attach_import();
            cx.notify();
            return;
        }
        // The SDK may have retired its marker after manual review in another
        // window. A missing receipt never authorizes another capture.
        let desk = self.shown.clone();
        cx.spawn(async move |this, cx| {
            let confirmed = cx
                .background_spawn(async move { desk.reconcile_inbox(&token, receipt.work).is_ok() })
                .await;
            let _ = this.update(cx, |app, cx| {
                if !app
                    .import_receipt()
                    .is_some_and(|r| r.token == token && !r.confirmed)
                {
                    return;
                }
                if confirmed {
                    app.mail.observe_import(&app.shown, None, Some(token.id()));
                    app.attach_import();
                } else {
                    app.mail.error =
                        Some("尚未查到匹配回执，原请求仍可能生效。请勿重复导入。".into());
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn text_line() -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(22.))
        .whitespace_normal()
        .flex_none()
}

fn text(value: impl Into<String>) -> Div {
    text_line().child(value.into())
}

fn citations(entries: &[Evidence]) -> Div {
    // This is the source check, separate from the formatted inbox reader.
    // Keep every delimiter and URL here so a copied excerpt remains exact.
    let mut list = column().gap_3().flex_none();
    for (index, source) in entries.iter().enumerate() {
        let m = if source.reported {
            "转述 · 未核实"
        } else {
            source.origin.label()
        };
        list = list.child(
            column()
                .gap_2()
                .flex_none()
                .when(index > 0, |s| {
                    s.pt_3().border_t_1().border_color(rgb(colors().rule))
                })
                .child(
                    row()
                        .flex_none()
                        .child(
                            text(&source.author)
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex_1(),
                        )
                        .child(
                            caption(m)
                                .text_size(px(11.))
                                .when(source.reported, |s| s.text_color(rgb(colors().amber))),
                        ),
                )
                .child(text(&source.text).contain_text_selection(format!("citation-{index}"))),
        );
    }
    if entries.iter().any(|e| e.reported) {
        list = list.child(
            caption("转述未经核实，请对照原文再调整日程。")
                .text_color(rgb(colors().amber))
                .line_height(px(20.)),
        );
    }
    list
}

impl Workbench {
    fn sources_menu(&self, cx: &mut Context<Self>) -> Div {
        let available = self.room.visible_env(&self.shown).is_some();
        let mut body = column().gap_1().flex_none();
        if !available {
            body = body.child(caption(if self.room.inventory_error.is_some() {
                "收件箱读取失败，请重新打开。"
            } else {
                "正在读取收件箱…"
            }));
        }
        if !self.mail.index.failed.is_empty() {
            body = body.child(
                caption("部分本机来源无法读取，请检查本机状态目录。")
                    .text_color(rgb(colors().amber)),
            );
        }
        for (i, origin) in Origin::ALL.into_iter().enumerate() {
            let count = self
                .inbox_entries()
                .filter(|(_, item)| self.mail.index.matches(item.id, Some(origin)))
                .count();
            body = body.child(
                control(format!("source-{i}"))
                    .w_full()
                    .h(px(36.))
                    .justify_start()
                    .child(icon(origin.icon(), colors().subtle))
                    .child(div().text_color(rgb(colors().text)).child(origin.label()))
                    .child(div().flex_1())
                    .child(
                        caption(match (available, count) {
                            (false, _) => "读取中".to_string(),
                            (true, 0) => "手动录入".to_string(),
                            _ => format!("{count} 条收件"),
                        })
                        .text_size(px(12.)),
                    )
                    .child(icon(Icon::Right, colors().muted))
                    .when(available, |b| {
                        b.on_click(
                            cx.listener(move |a, _, w, cx| a.filter_source(Some(origin), w, cx)),
                        )
                    }),
            );
        }
        body = body.child(
            caption("仅查看本机导入和当前范围的收件，未连接外部服务。")
                .mt_1()
                .text_size(px(12.))
                .line_height(px(20.)),
        );
        if let Some(receipt) = self.import_receipt()
            && let Some(job) = &self.mail.pending
        {
            let token = receipt.token;
            let label = if receipt.confirmed {
                "重试保存原文"
            } else {
                "核对原回执"
            };
            body = body
                .child(text(format!(
                    "待核对  {} · {}",
                    job.title,
                    short_code(receipt.work)
                )))
                .child(citations(&job.sources))
                .child(
                    button("recover-sources", label)
                        .on_click(cx.listener(move |a, _, _, cx| a.recover_sources(token, cx))),
                );
            if self.shown.write_status() == WriteStatus::Ready {
                body = body.child(button("discard-sources", "放弃本机暂存…").on_click(
                    cx.listener(move |a, _, w, cx| a.open_sheet(Sheet::Discard(token), w, cx)),
                ));
            }
        }
        body
    }

    fn letter_controls(&self, draft: &Draft, height: f32, cx: &mut Context<Self>) -> Div {
        let reply = matches!(draft.action, Action::Reply(_));
        let mut form = column().flex_none().gap_2();
        let input = |label: &'static str, field: &Entity<InputState>| {
            column().flex_none().gap_1().child(caption(label)).child(
                Input::new(field)
                    .w_full()
                    .bg(rgb(colors().field))
                    .aria_label(label)
                    .disabled(self.sending),
            )
        };
        if !reply {
            let mut tabs = row().gap_1().flex_wrap();
            for origin in Origin::ALL {
                tabs = tabs.child(
                    control(origin.label())
                        .px_2()
                        .text_size(px(12.))
                        .h(px(27.))
                        .when(origin == draft.origin, |s| {
                            s.bg(rgb(colors().select)).text_color(rgb(colors().accent))
                        })
                        .child(origin.label())
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if !app.sending
                                && let Some(Sheet::Edit(d)) = &mut app.mail.sheet
                            {
                                d.origin = origin;
                                cx.notify();
                            }
                        })),
                );
            }
            form = form.child(tabs);
        }
        form = form.child(input(
            if reply {
                "收件人（可留空）"
            } else {
                "来源名称"
            },
            &draft.address,
        ));
        if matches!(draft.action, Action::Append(_)) {
            form = form.child(caption(format!("补充到  {}", draft.original.subject)).truncate());
        } else {
            form = form.child(input("主题", &draft.subject));
        }
        let label = if reply {
            "回复正文"
        } else {
            "原文摘录"
        };
        form = form.child(caption(label)).child(
            Textarea::new(&draft.body)
                .bg(rgb(colors().field))
                .aria_label(label)
                .h(px((height * 0.2).clamp(90., 150.)))
                .w_full()
                .flex_none()
                .disabled(self.sending),
        );
        if !reply {
            form = form.child(
                control("reported")
                    .justify_start()
                    .px_0()
                    .child(icon(
                        if draft.reported {
                            Icon::Check
                        } else {
                            Icon::Multi
                        },
                        if draft.reported {
                            colors().accent
                        } else {
                            colors().muted
                        },
                    ))
                    .child(if draft.reported {
                        "已标为转述 · 待核实"
                    } else {
                        "标为转述 · 待核实"
                    })
                    .on_click(cx.listener(|app, _, _, cx| {
                        if !app.sending
                            && let Some(Sheet::Edit(d)) = &mut app.mail.sheet
                        {
                            d.reported = !d.reported;
                            cx.notify();
                        }
                    })),
            );
        }
        form.child(
            caption(match draft.action {
                Action::Reply(_) => "仅在此设备上保留草稿，不会发送邮件。",
                Action::Append(_) => "依据仅保存在此设备，不会修改工作区收件。",
                Action::Import => "主题将写入当前范围的收件箱，来源与正文仅保存在此设备。",
            })
            .text_size(px(12.))
            .line_height(px(20.)),
        )
    }

    pub(in crate::desk::ui) fn mail_overlay(
        &self,
        body: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let sheet = self.mail.sheet.as_ref().expect("mail sheet");
        let mut footer = row().gap_2().flex_none().flex_wrap();
        let mut submit = None;
        let (name, contents) = match sheet {
            Sheet::Sources => {
                let loaded = self.room.visible_env(&self.shown).is_some();
                footer = footer
                    .child(
                        control("source-reset")
                            .child("全部收件")
                            .on_click(cx.listener(|a, _, w, cx| a.filter_source(None, w, cx))),
                    )
                    .child(div().flex_1());
                if self.mail.has_import() {
                    footer = footer.child(caption("请先在原范围核对上次导入"))
                } else if loaded
                    && self.shown.can_write_work()
                    && self.can_write()
                    && self.offline.is_none()
                {
                    footer = footer
                        .child(button("example-source", "导入示例").on_click(
                            cx.listener(|a, _, w, cx| a.open_sheet(Sheet::Example, w, cx)),
                        ))
                        .child(primary_button("new-source", "导入原文").on_click(
                            cx.listener(|a, _, w, cx| a.start_letter(Action::Import, w, cx)),
                        ));
                } else if loaded {
                    footer = footer.child(caption("当前范围暂不可写"))
                }
                ("数据源管理", self.sources_menu(cx))
            }
            Sheet::Discard(token) => {
                let token = *token;
                footer =
                    footer
                        .child(button("keep-sources", "保留原文").on_click(
                            cx.listener(|a, _, w, cx| a.open_sheet(Sheet::Sources, w, cx)),
                        ))
                        .child(
                            button("confirm-discard", "放弃本机暂存").on_click(cx.listener(
                                move |a, _, w, cx| {
                                    if a.shown.write_status() == WriteStatus::Ready
                                        && a.import_receipt().is_some_and(|r| r.token == token)
                                    {
                                        a.mail.pending = None;
                                    }
                                    a.open_sheet(Sheet::Sources, w, cx);
                                },
                            )),
                        );
                ("放弃本机暂存？", column().child(text("尚未关联的原文将丢失。此操作不会撤回工作区收件，原请求仍可能生效。请先核对收件箱，避免重复导入。")))
            }
            Sheet::Example => {
                submit = Some("记入收件箱");
                (
                    "导入本地示例",
                    column()
                        .flex_none()
                        .gap_3()
                        .child(text(EXAMPLE_TITLE).font_weight(FontWeight::SEMIBOLD))
                        .child(citations(&store::example()))
                        .child(caption("示例主题会写入当前工作区。三份原文仅保存在本机。")),
                )
            }
            Sheet::Change(id) => {
                footer = footer.justify_end().child(
                    button("return-to-original", "返回收件")
                        .on_click(cx.listener(|app, _, w, cx| app.close_mail(w, cx))),
                );
                ("拟定工作变更", self.changes(*id, cx))
            }
            Sheet::Evidence(id) => {
                let entries = self.mail.index.sources(*id);
                let id = *id;
                let detail = if let Some(item) = self.mail_item(id) {
                    footer = footer
                        .child(button("append-source", "补充依据").on_click(cx.listener(
                            move |a, _, w, cx| a.start_letter(Action::Append(id), w, cx),
                        )))
                        .child(div().flex_1())
                        .child(
                            primary_button(
                                "return-receipt",
                                if item.inbox {
                                    "返回收件"
                                } else {
                                    "返回工作"
                                },
                            )
                            .on_click(cx.listener(|a, _, w, cx| a.close_mail(w, cx))),
                        );
                    if entries.is_empty() {
                        column()
                            .gap_3()
                            .child(caption(format!(
                                "{} · {}",
                                scope_caption(&self.shown, item.home),
                                short_code(id)
                            )))
                            .child(text(&item.title).contain_text_selection("receipt-source"))
                            .child(caption(
                                "这条速记没有附加材料。可以补充邮件、日历更新或其他依据。",
                            ))
                    } else {
                        citations(entries)
                    }
                } else {
                    column().child(caption("原收件不在当前范围，请重新核对。"))
                };
                ("原始来源", detail)
            }
            Sheet::Edit(draft)
                if !draft.seen.same_scope(&self.shown)
                    || draft
                        .action
                        .target()
                        .is_some_and(|id| self.mail_item(id).is_none()) =>
            {
                (
                    "核对原收件",
                    column().child(caption("原收件暂不可见，正在等待核对。可关闭以取消编辑。")),
                )
            }
            Sheet::Edit(draft) => {
                let (name, button) = match draft.action {
                    Action::Reply(_) => ("回复草稿", "保存草稿"),
                    Action::Import => ("导入原文", "记入收件箱"),
                    Action::Append(_) => ("补充原始来源", "保存依据"),
                };
                footer = footer.child(
                    control("copy-letter")
                        .child(icon(Icon::Duplicate, colors().muted))
                        .child("复制")
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(Sheet::Edit(d)) = &app.mail.sheet
                                && d.seen.same_scope(&app.shown)
                                && !app.lost_access()
                                && d.action
                                    .target()
                                    .is_none_or(|id| app.mail_item(id).is_some())
                            {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                    d.value(cx).copy(),
                                ));
                            }
                        })),
                );
                submit = Some(button);
                (name, self.letter_controls(draft, height, cx))
            }
        };
        if let Some(label) = submit {
            footer = footer
                .child(div().flex_1())
                .child(
                    control("cancel-letter")
                        .child("取消")
                        .on_click(cx.listener(|a, _, w, cx| a.close_mail(w, cx))),
                )
                .child(
                    primary_button(
                        "submit-letter",
                        if self.sending {
                            "正在保存…"
                        } else {
                            label
                        },
                    )
                    .on_click(cx.listener(|a, _, w, cx| a.commit_sheet(w, cx))),
                );
        }
        let content = column()
            .id("mail-body-scroll")
            .overflow_y_scroll()
            .child(contents);
        let panel = dialog(width)
            .w(px(430.))
            .max_w_full()
            .max_h(px((height - 40.).max(220.)))
            .p(px(18.))
            .gap_3()
            .child(
                row()
                    .flex_none()
                    .child(title(name).text_size(px(16.)))
                    .child(div().flex_1())
                    .child(
                        control("close-mail")
                            .aria_label("关闭")
                            .size(px(26.))
                            .px_0()
                            .child(icon(Icon::Close, colors().muted))
                            .on_click(cx.listener(|a, _, w, cx| a.close_mail(w, cx))),
                    ),
            )
            .child(content)
            .children(
                self.mail
                    .error
                    .as_ref()
                    .or(self.error.as_ref())
                    .map(|error| {
                        caption(error)
                            .text_color(rgb(colors().red))
                            .line_clamp(2)
                            .flex_none()
                    }),
            )
            .child(footer.pt_3().border_t_1().border_color(rgb(colors().rule)));
        window_content()
            .relative()
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|app, event: &gpui_kit::KeyDownEvent, w, cx| {
                let k = &event.keystroke;
                if matches!(&app.mail.sheet,Some(Sheet::Edit(draft)) if draft.composing(cx)) {
                    return;
                }
                if k.key == "escape" {
                    cx.stop_propagation();
                    if !event.is_held {
                        app.close_mail(w, cx)
                    }
                } else if k.key == "s" && k.modifiers.control {
                    cx.stop_propagation();
                    if !event.is_held && matches!(app.mail.sheet, Some(Sheet::Edit(_))) {
                        app.commit_sheet(w, cx)
                    }
                }
            }))
            .child(self.header(width, cx))
            .child(body)
            .children(crate::components::backdrop::layer(true))
            .child(dialog_overlay(panel.id("mail-dialog")))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::item;
    use super::*;
    fn reservation() -> (Id, Pending) {
        let token = format!(
            "write/sdk/{}/{}/{}/-/{}/{}",
            Id::from_u128(1),
            Id::from_u128(2),
            Id::from_u128(3),
            Id::from_u128(1),
            Id::new_v4()
        );
        (Id::from_u128(34), token.parse().unwrap())
    }

    fn importing(desk: &Desk) -> MailState {
        MailState {
            sheet: Some(Sheet::Example),
            pending: Some(Import {
                seen: Observation::capture(desk),
                cursor: desk.view.cursor.clone(),
                title: item(22, desk.scope, true).title,
                sources: store::example(),
                receipt: None,
            }),
            ..Default::default()
        }
    }

    fn inventory(desk: &Desk) -> Environment {
        Environment {
            cursor: desk.view.cursor.clone(),
            date: desk.view.date,
            scopes: vec![],
            items: vec![item(22, desk.scope, true), item(34, desk.scope, true)],
            resources: vec![],
            labels: Default::default(),
            members: vec![],
            relations: vec![],
            today: Default::default(),
            editable: true,
        }
    }

    #[test]
    fn uncertain_import_blocks_replay_and_only_accepts_its_original_receipt() {
        let mut desk = crate::desk::tests::desk();
        let mut mail = importing(&desk);
        let (work, token) = reservation();
        let unrelated = reservation().1;
        assert!(!mail.has_import());
        mail.observe_import(&desk, Some((work, token)), None);
        assert!(mail.has_import());
        assert!(!mail.open());
        std::sync::Arc::make_mut(&mut desk.view).cursor.seq += 1;
        let env = inventory(&desk);
        let target = |mail: &MailState| created_id(mail.pending.as_ref().unwrap(), &env, &desk);
        assert_eq!(target(&mail), None);
        mail.observe_import(&desk, Some((Id::new_v4(), unrelated)), Some(unrelated.id()));
        assert_eq!(target(&mail), None);
        let mut other = desk.clone();
        other.scope = Id::new_v4();
        mail.observe_import(&other, None, Some(token.id()));
        assert_eq!(target(&mail), None);
        mail.observe_import(&desk, None, Some(token.id()));
        assert_eq!(target(&mail), Some(work));
        // A later unrelated write cannot unset a known acknowledgement.
        mail.observe_import(&desk, None, Some(unrelated.id()));
        assert_eq!(target(&mail), Some(work));
    }

    #[test]
    fn saved_import_waits_for_current_inventory_and_survives_concurrent_edits() {
        let mut desk = crate::desk::tests::desk();
        let mut mail = importing(&desk);
        let (work, token) = reservation();
        mail.observe_import(&desk, Some((work, token)), Some(token.id()));
        assert!(mail.has_import());
        assert!(!mail.open());
        let op = mail.pending.as_ref().unwrap();
        let mut env = inventory(&desk);
        assert_eq!(created_id(op, &env, &desk), None);
        std::sync::Arc::make_mut(&mut desk.view).cursor.seq += 4;
        assert_eq!(created_id(op, &env, &desk), None);
        env.cursor = desk.view.cursor.clone();
        env.items.push(item(56, desk.scope, true));
        env.items[1].title = "改名后的原收件".into();
        assert_eq!(created_id(op, &env, &desk), Some(work));
        env.items[1].inbox = false;
        assert_eq!(created_id(op, &env, &desk), None);
        env.items[1].inbox = true;
        env.items[1].home = Id::new_v4();
        assert_eq!(created_id(op, &env, &desk), None);
        env.items[1].home = desk.scope;
        std::sync::Arc::make_mut(&mut desk.view).cursor.epoch = Id::new_v4();
        env.cursor = desk.view.cursor.clone();
        assert_eq!(created_id(op, &env, &desk), None);
    }
}
