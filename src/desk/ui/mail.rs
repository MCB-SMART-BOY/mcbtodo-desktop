//! Private excerpts never enter the shared inbox without a second, explicit
//! decision. Live catalog pages are owned only by this overlay.
mod render;
use super::*;
use crate::{
    private_mail::{Entry, Incoming, Status, Store},
    sources::{Catalog, Choice, Listing, Review},
};
use anyhow::{Context as _, Result, ensure};
use mcbtodo_client::{model::WorkspacePaths, vault::Page as Offset};
use std::time::Instant;

#[derive(Clone)]
enum Intent {
    Close,
    Library,
    ReturnList,
    Paste,
    Connect,
    Native,
    Browse,
    Next,
    Prev,
    Read(usize),
    View(Id, u64),
    Pick(usize),
    Keep,
    Preview,
    Ask,
    Back,
    KeepDraft,
    Analyze,
    Capture,
    Link,
    Commit,
    Reconcile,
    Mark(Status),
    Unlink(usize),
    Export,
    Forget,
    Erase,
    Update,
    Discard,
}

struct Live {
    lifetime: Arc<()>,
    source: Catalog,
    list: Listing,
    opened: Option<(Choice, String)>,
    review: Option<Review>,
    answer: Option<String>,
    checked: Instant,
    checking: bool,
}
enum PageState {
    Library,
    Paste(Option<Box<Entry>>),
    Connect,
    Source(Box<Live>),
}

enum Confirm {
    Share {
        seen: Observation,
        excerpt: String,
        title: String,
        link: Option<Id>,
    },
    Forget,
    Discard,
}

pub(in crate::desk) struct Mail {
    pub(in crate::desk) seen: Observation,
    store: Store,
    items: Vec<Entry>,
    selected: Option<Id>,
    list_open: Option<bool>,
    read_formatted: bool,
    page: PageState,
    path: Entity<InputState>,
    text: Entity<TextareaState>,
    subject: Entity<InputState>,
    draft: Entity<TextareaState>,
    question: Entity<InputState>,
    pub(in crate::desk) busy: Option<Id>,
    confirm: Option<Confirm>,
    notice: String,
}

fn change(field: &Entity<InputState>, v: &str, w: &mut Window, cx: &mut Context<Workbench>) {
    field.update(cx, |s, cx| s.set_value(v.to_string(), w, cx));
}
fn write(field: &Entity<TextareaState>, v: &str, w: &mut Window, cx: &mut Context<Workbench>) {
    field.update(cx, |s, cx| s.set_value(v.to_string(), w, cx));
}
impl Mail {
    fn new(desk: &Desk, w: &mut Window, cx: &mut Context<Workbench>) -> Result<Self> {
        let paths =
            WorkspacePaths::from_home(std::env::home_dir().context("无法定位本机私有目录")?);
        paths.prepare_state()?;
        let store = Store::open(&paths.state_dir(), desk)?;
        let items = store.list()?;
        Ok(Self {
            seen: Observation::capture(desk),
            store,
            items,
            selected: None,
            list_open: None,
            read_formatted: false,
            page: PageState::Library,
            path: cx
                .new(|cx| InputState::new(w, cx).placeholder("单一来源的委托 JSON 文件绝对路径")),
            text: cx.new(|cx| {
                TextareaState::new(w, cx)
                    .rows(3)
                    .placeholder("粘贴原文，或点选上方的一段文字")
            }),
            draft: cx.new(|cx| {
                TextareaState::new(w, cx)
                    .rows(2)
                    .placeholder("只给自己看的下一步")
            }),
            question: cx.new(|cx| InputState::new(w, cx).placeholder("向当前 Agent 提一个问题")),
            subject: cx.new(|cx| InputState::new(w, cx).placeholder("由你填写标题")),
            busy: None,
            confirm: None,
            notice: String::new(),
        })
    }
    fn entry(&self) -> Result<&Entry> {
        self.items
            .iter()
            .find(|e| Some(e.id) == self.selected)
            .context("请先选中摘录")
    }
    pub(super) fn blocks_lookup(&self, cx: &App) -> bool {
        self.busy.is_some()
            || self.confirm.is_some()
            || matches!(&self.page, PageState::Source(live) if live.review.is_some())
            || self.composing(cx)
    }
    fn composing(&self, cx: &App) -> bool {
        [&self.path, &self.subject, &self.question]
            .iter()
            .any(|s| s.read(cx).is_composing())
            || self.draft.read(cx).is_composing()
            || self.text.read(cx).is_composing()
    }
    fn editing(&self, cx: &App) -> bool {
        self.dirty(cx)
            || self.blocks_lookup(cx)
            || !self.subject.read(cx).value().is_empty()
            || !self.question.read(cx).value().is_empty()
            || matches!(&self.page, PageState::Connect if !self.path.read(cx).value().is_empty())
            || matches!(&self.page, PageState::Source(live) if live.opened.is_some())
    }
    pub(in crate::desk) fn dirty(&self, cx: &App) -> bool {
        let original = self.entry().ok().map_or("", |e| e.draft.as_str());
        self.draft.read(cx).value().as_str() != original
            || matches!(self.page, PageState::Paste(_))
                && (!self.text.read(cx).value().is_empty()
                    || !self.subject.read(cx).value().is_empty())
    }
    fn clear(&mut self, w: &mut Window, cx: &mut Context<Workbench>) {
        self.read_formatted = false;
        self.selected = None;
        self.confirm = None;
        write(&self.text, "", w, cx);
        write(&self.draft, "", w, cx);
        change(&self.subject, "", w, cx);
        change(&self.question, "", w, cx);
        self.notice.clear();
    }
    fn view(&mut self, id: Id, w: &mut Window, cx: &mut Context<Workbench>) -> Result<()> {
        self.clear(w, cx);
        self.page = PageState::Library;
        self.selected = Some(id);
        let entry = self.entry()?;
        write(&self.draft, &entry.draft, w, cx);
        if entry.message.body.len() <= 8192 {
            write(&self.text, &entry.message.body, w, cx);
        }
        Ok(())
    }
    fn reload(
        &mut self,
        selected: Option<Id>,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) -> Result<()> {
        let items = self.store.list()?;
        self.clear(w, cx);
        self.page = PageState::Library;
        self.items = items;
        if let Some(id) = selected.filter(|&id| self.items.iter().any(|e| e.id == id)) {
            self.view(id, w, cx)?;
        }
        Ok(())
    }
    fn live(&self) -> Result<&Live> {
        match &self.page {
            PageState::Source(d) => Ok(d),
            _ => anyhow::bail!("请重新选择资料来源"),
        }
    }
}

impl Workbench {
    pub(super) fn leave_private_mail(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(mail) = &mut self.private_mail else {
            return true;
        };
        if mail.editing(cx) {
            mail.notice = "请先处理私人输入或关闭原文，再前往搜索结果。".into();
            cx.notify();
            return false;
        }
        self.mail_intent(Intent::Close, w, cx);
        self.private_mail.is_none()
    }

    pub(in crate::desk) fn open_mail(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending
            || self.form.is_some()
            || self.room.editing()
            || self.shown.confirm
            || self.read_denied
            || self.lookup.is_some()
            || self.palette.is_some()
            || self.settings.is_some()
            || self.weekly.is_open()
            || self.private_mail.is_some()
        {
            return;
        }
        #[cfg(feature = "team")]
        if self.team_panel.editing() {
            return;
        }
        match Mail::new(&self.shown, w, cx) {
            Ok(data) => {
                self.private_mail = Some(data);
                w.focus(&self.focus, cx);
            }
            Err(e) => self.notice = Some(e.to_string()),
        }
        cx.notify();
    }
    fn mail_job<T: Send + 'static>(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(Arc<Desk>) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Mail, T, &mut Window, &mut Context<Self>) -> Result<()> + 'static,
    ) {
        let Some(m) = self.private_mail.as_mut() else {
            return;
        };
        let token = Id::new_v4();
        m.busy = Some(token);
        m.notice = "正在核对…".into();
        let desk = Arc::clone(&self.shown);
        cx.spawn_in(w, async move |this, cx| {
            let result = cx.background_spawn(async move { run(desk) }).await;
            let _ = this.update_in(cx, |app, w, cx| {
                let Some(m) = app.private_mail.as_mut() else {
                    return;
                };
                if m.busy != Some(token) || !m.seen.same_scope(&app.shown) || app.read_denied {
                    return;
                }
                m.busy = None;
                m.notice.clear();
                if let Err(e) = result.and_then(|value| done(m, value, w, cx)) {
                    if matches!(m.page, PageState::Source(_)) {
                        m.clear(w, cx);
                        m.page = PageState::Connect;
                    }
                    m.notice = format!("未完成 · {e}");
                }
                cx.notify();
            });
        })
        .detach();
    }
    // While a source is displayed, periodically verify access. Reread
    // only the page and the single explicitly opened document.
    pub(in crate::desk) fn check_mail(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.private_mail.as_mut() else {
            return;
        };
        if !m.seen.same_scope(&self.shown) || self.read_denied {
            self.private_mail = None;
            cx.notify();
            return;
        }
        let PageState::Source(live) = &mut m.page else {
            return;
        };
        if live.checking || live.checked.elapsed() < Duration::from_secs(5) {
            return;
        }
        live.checking = true;
        let source = live.source.clone();
        let opened = live.opened.clone();
        let page = live.list.page;
        let observed = live.list.rows.clone();
        let since = live.checked;
        cx.spawn_in(w, async move |this, cx| {
            let valid = cx
                .background_spawn(async move {
                    source
                        .list(page)
                        .is_ok_and(|l| l.rows == observed && (opened.is_none() || l.readable))
                        && opened.is_none_or(|(choice, body)| {
                            source.read(&choice).is_ok_and(|b| b == body)
                        })
                })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                let Some(m) = &mut app.private_mail else {
                    return;
                };
                let PageState::Source(live) = &mut m.page else {
                    return;
                };
                if live.checked != since {
                    return;
                }
                if !valid {
                    if m.busy.is_some() {
                        app.shown.cancel_agent();
                    }
                    m.clear(w, cx);
                    m.busy = None;
                    m.page = PageState::Connect;
                    m.notice = "来源、正文或授权发生变化。已清除本次内容，请重新连接。".into();
                    cx.notify();
                } else {
                    live.checking = false;
                    live.checked = Instant::now();
                }
            });
        })
        .detach();
    }
    fn mail_intent(&mut self, action: Intent, w: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = self.handle_mail(action, w, cx)
            && let Some(m) = &mut self.private_mail
        {
            m.notice = e.to_string();
        }
        cx.notify();
    }
    fn handle_mail(
        &mut self,
        action: Intent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Intent::*;
        let current = Observation::capture(&self.shown);
        let connected = self.offline.is_none() && !self.read_denied;
        let online = self.can_write() && connected;
        let Some(m) = &mut self.private_mail else {
            return Ok(());
        };
        if !m.seen.same_scope(&self.shown) || self.read_denied {
            self.private_mail = None;
            return Ok(());
        }
        if matches!(action, Close) && m.confirm.is_some() {
            m.confirm = None;
            return Ok(());
        }
        if m.busy.is_some() {
            if matches!(action, Close) && matches!(m.page, PageState::Source(_)) {
                self.shown.cancel_agent();
                self.private_mail = None;
                w.focus(&self.focus, cx);
            }
            return Ok(());
        }
        if m.dirty(cx)
            && !matches!(
                action,
                KeepDraft | Keep | Discard | Back | Analyze | Pick(_)
            )
        {
            if matches!(action, Close | Library) {
                m.confirm = Some(Confirm::Discard);
            }
            anyhow::bail!("请先保存或明确放弃本次编辑。");
        }
        let text = m.text.read(cx).value().trim().to_owned();
        let subject = m.subject.read(cx).value().trim().to_owned();
        let store = m.store.clone();
        m.notice.clear();
        match action {
            Close | Discard => {
                if matches!(action, Discard) && !matches!(m.confirm, Some(Confirm::Discard)) {
                    return Ok(());
                }
                self.private_mail = None;
                w.focus(&self.focus, cx);
            }
            Library => m.reload(None, w, cx)?,
            Paste | Update => {
                let old = if matches!(action, Update) {
                    Some(Box::new(m.entry()?.clone()))
                } else {
                    None
                };
                m.clear(w, cx);
                if let Some(entry) = &old {
                    change(&m.subject, &entry.message.subject, w, cx);
                }
                m.page = PageState::Paste(old);
                m.text.update(cx, |s, cx| s.focus(w, cx));
            }
            Connect => {
                m.clear(w, cx);
                m.page = PageState::Connect;
                m.path.update(cx, |s, cx| s.focus(w, cx));
            }
            Browse | Native | Next | Prev => {
                let path = m.path.read(cx).value().to_string();
                let (existing, page) = if matches!(action, Next | Prev) {
                    let l = m.live()?;
                    let p = if matches!(action, Next) {
                        l.list.next.context("已经是最后一页")?
                    } else {
                        Offset::new(l.list.page.offset().saturating_sub(8), 8)?
                    };
                    (Some(l.source.clone()), p)
                } else {
                    (None, Offset::new(0, 8)?)
                };
                m.clear(w, cx);
                m.page = PageState::Connect;
                self.mail_job(
                    w,
                    cx,
                    move |desk| {
                        let source = match existing {
                            Some(s) => s,
                            None if matches!(action, Native) => Catalog::native(&desk)?,
                            _ => Catalog::mail(&path)?,
                        };
                        let list = source.list(page)?;
                        Ok((source, list))
                    },
                    |m, (source, list), w, cx| {
                        m.clear(w, cx);
                        m.page = PageState::Source(Box::new(Live {
                            lifetime: Arc::new(()),
                            source,
                            list,
                            opened: None,
                            answer: None,
                            review: None,
                            checked: Instant::now(),
                            checking: false,
                        }));
                        Ok(())
                    },
                );
            }
            ReturnList => {
                m.clear(w, cx);
                if let PageState::Source(l) = &mut m.page {
                    l.opened = None;
                    l.review = None;
                    l.answer = None;
                }
            }
            View(id, revision) => {
                ensure!(
                    m.items
                        .iter()
                        .any(|e| e.id == id && e.message.revision == revision),
                    "摘录已变化，请刷新"
                );
                m.view(id, w, cx)?;
                if self.panels.viewport < 640. {
                    m.list_open = Some(false);
                }
            }
            Read(idx) => {
                let l = m.live()?;
                let choice = l.list.rows.get(idx).context("请刷新")?.clone();
                let source = l.source.clone();
                m.clear(w, cx);
                if let PageState::Source(l) = &mut m.page {
                    l.opened = None;
                    l.review = None;
                    l.answer = None;
                }
                self.mail_job(
                    w,
                    cx,
                    move |_| Ok((choice.clone(), source.read(&choice)?)),
                    |m, pair, _, _| {
                        if let PageState::Source(l) = &mut m.page {
                            l.opened = Some(pair);
                        }
                        Ok(())
                    },
                );
            }
            Pick(i) => {
                let raw = match &m.page {
                    PageState::Source(l) => &l.opened.as_ref().context("请打开正文")?.1,
                    _ => &m.entry()?.message.body,
                };
                let picked = raw.lines().nth(i).context("原文已更新")?;
                write(&m.text, picked, w, cx);
            }
            Keep => {
                ensure!(
                    !text.is_empty() && !subject.is_empty(),
                    "请填写要保留的内容和私人标题"
                );
                let mut item = Incoming {
                    source: "手动摘录".into(),
                    account: "本人".into(),
                    id: Id::new_v4().to_string(),
                    revision: 1,
                    subject,
                    body: text,
                };
                match &m.page {
                    PageState::Paste(old) => {
                        if let Some(old) = old {
                            m.store.revise(old, &item.subject, &item.body)?;
                            m.reload(Some(old.id), w, cx)?;
                        } else {
                            m.reload(Some(store.keep_selection(item)?), w, cx)?;
                        }
                        m.notice = "已保存到本机，未写入工作区。".into();
                    }
                    PageState::Source(l) => {
                        let (choice, body) = l.opened.clone().context("请先打开原文")?;
                        ensure!(body.contains(&item.body), "摘录须是原文中连续的一段");
                        let source = l.source.clone();
                        item.source = "本人选段".into();
                        self.mail_job(
                            w,
                            cx,
                            move |_| {
                                ensure!(source.read(&choice)? == body, "正文已变化");
                                Ok(item)
                            },
                            |m, item, w, cx| {
                                let id = m.store.keep_selection(item)?;
                                m.reload(Some(id), w, cx)?;
                                m.notice =
                                    "已保留选段。来源地址、账号、原件和授权均未复制。".into();
                                Ok(())
                            },
                        );
                    }
                    _ => {}
                }
            }
            Preview | Ask => {
                ensure!(
                    self.shown.agent_project().is_none(),
                    "一次性问答需在会话中改用受限连接。未发送本次选段。"
                );
                ensure!(online, "请在工作台重新连接后核对");
                let live = m.live()?;
                let (choice, body) = live.opened.clone().context("请先打开原文")?;
                let active = Arc::downgrade(&live.lifetime);
                let source = live.source.clone();
                let question = m.question.read(cx).value().trim().to_owned();
                let confirm = if matches!(action, Ask) {
                    Some(live.review.clone().context("请先预览")?)
                } else {
                    None
                };
                self.mail_job(
                    w,
                    cx,
                    move |desk| {
                        source.review(
                            &desk,
                            &choice,
                            &body,
                            &text,
                            &question,
                            confirm.as_ref().map(|review| (review, &active)),
                        )
                    },
                    |m, (review, answer), _, _| {
                        if let PageState::Source(l) = &mut m.page {
                            l.review = answer.is_none().then_some(review);
                            l.answer = answer;
                        }
                        Ok(())
                    },
                );
            }
            Back => {
                m.confirm = None;
                if let PageState::Source(l) = &mut m.page {
                    l.review = None;
                }
            }
            KeepDraft | Mark(_) | Unlink(_) => {
                let entry = m.entry()?;
                let id = entry.id;
                match action {
                    KeepDraft => store.save_draft(entry, &m.draft.read(cx).value())?,
                    Mark(status) => store.mark(entry, status)?,
                    Unlink(i) => {
                        store.unlink(entry, entry.decisions.get(i).context("没有该记录")?)?
                    }
                    _ => unreachable!(),
                }
                m.reload(Some(id), w, cx)?;
                m.notice = "本机摘录已更新。".into();
            }
            Analyze => m.notice = store.analyze(m.entry()?, &text)?,
            Export => {
                m.notice = format!(
                    "已导出未加密的私人记录，请妥善保管 · {}",
                    store.export()?.display()
                )
            }
            Forget => m.confirm = Some(Confirm::Forget),
            Erase => {
                ensure!(matches!(m.confirm, Some(Confirm::Forget)), "请重新核对");
                store.forget(m.entry()?)?;
                m.reload(None, w, cx)?;
                m.notice = "已清除这份本机记录，原件、导出副本和工作区不变。".into();
            }
            Capture | Link => {
                ensure!(online, "请重新连接并核对工作区");
                ensure!(
                    !text.is_empty()
                        && text.len() <= 8192
                        && m.entry()?.message.body.contains(&text),
                    "请从当前摘录选一段原文，最多 8192 字节"
                );
                let link = if matches!(action, Link) {
                    let id = self.shown.focus.context("请先在工作台选中要关联的工作")?;
                    ensure!(
                        self.shown.view.rows.iter().any(|r| r.item.id == id),
                        "选中的工作已不可见"
                    );
                    Some(id)
                } else {
                    ensure!(
                        self.shown.can_write_work() && !subject.is_empty(),
                        "请核对写入权限并填写工作标题"
                    );
                    None
                };
                m.confirm = Some(Confirm::Share {
                    seen: current,
                    excerpt: text,
                    title: subject,
                    link,
                });
            }
            Commit | Reconcile => {
                ensure!(
                    connected && (matches!(action, Reconcile) || online),
                    "请重新连接"
                );
                let entry = m.entry()?.clone();
                let id = entry.id;
                let dispatch = if matches!(action, Commit) {
                    let Some(Confirm::Share {
                        seen,
                        title,
                        excerpt,
                        link,
                    }) = m.confirm.take()
                    else {
                        anyhow::bail!("请先预览")
                    };
                    ensure!(current == seen, "工作区已更新，请重新预览");
                    Some((title, excerpt, link))
                } else {
                    None
                };
                self.mail_job(
                    w,
                    cx,
                    move |mut desk| {
                        let desk = Arc::make_mut(&mut desk);
                        Ok(match dispatch {
                            Some((_, excerpt, Some(work))) => {
                                store.link(desk, &entry, &excerpt, work)
                            }
                            Some((title, excerpt, None)) => {
                                store.capture(desk, &entry, &excerpt, &title)
                            }
                            None => store.reconcile(desk, &entry),
                        })
                    },
                    move |m, result, w, cx| {
                        m.reload(Some(id), w, cx)?;
                        result?;
                        m.notice = "已核对结果，请查看下方处理记录。".into();
                        Ok(())
                    },
                );
            }
        }
        Ok(())
    }
}
