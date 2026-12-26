//! One visible selection and one in-flight request. Navigation history contains
//! only Tab::Sources. Never store a body, a grant or a recipient there.
use super::*;
use anyhow::{Context as _, Result, ensure};
use mcbtodo_client::model::workspace::Relation;
use mcbtodo_client::vault::{
    Ability, Address, Page as WindowPage, Resolution, Resource, ResourcePage, Source as Provider,
    VaultIdentity,
};
mod actions;
#[cfg(test)]
mod tests;
mod view;

#[derive(Clone, PartialEq, Eq)]
struct Access {
    base: Cursor,
    scope: Id,
    user: Id,
    session: Option<Id>,
    inventory: u64,
}

#[derive(Default)]
pub(super) struct Sources {
    access: Option<Access>,
    request: Option<Id>,
    providers: Vec<Provider>,
    active: usize,
    origin: Option<VaultIdentity>,
    readable: bool,
    page: WindowPage,
    next: Option<WindowPage>,
    omitted: usize,
    rows: Vec<Resource>,
    saved: bool,
    index: usize,
    scroll: ScrollHandle,
    reading: Option<Reading>,
    screen: Screen,
    notice: Option<String>,
}

impl Room {
    // Never put labels, prompts or service names in the window switcher.
    pub(in crate::desk) fn source_title(&self) -> &'static str {
        match &self.sources.screen {
            Screen::List if self.sources.saved => "已关联",
            Screen::List | Screen::Busy(_) => "资料来源",
            Screen::Read => "阅读资料",
            Screen::Compose(_) => "资料提问",
            Screen::Preview(_) => "发送预览",
            Screen::Answer(_) => "本次回复",
            Screen::Replace => "替换引用",
            Screen::Confirm(..) => "确认引用变更",
        }
    }
}

#[derive(Default)]
enum Screen {
    #[default]
    List,
    Busy(&'static str),
    Read,
    Compose(Entity<InputState>),
    Preview(Review),
    Answer(String),
    Replace,
    Confirm(String, Change),
}

#[derive(Clone)]
enum Change {
    Cite { item: Id, replace: Option<Id> },
    Local(ResourceEdit),
}

#[derive(Clone)]
struct Reading {
    resource: Resource,
    text: String,
}

#[derive(Clone, PartialEq, Eq)]
struct Recipient {
    agent: String,
    model: Option<(String, bool)>,
    endpoint: Option<String>,
}

impl Recipient {
    fn new(agent: &str, model: Option<(&str, bool)>, endpoint: Option<&str>) -> Self {
        Self {
            agent: agent.to_owned(),
            model: model.map(|(name, personal)| (name.to_owned(), personal)),
            endpoint: endpoint.map(str::to_owned),
        }
    }
}

#[derive(Clone)]
struct Review {
    recipient: Recipient,
    question: String,
    body: String,
}

impl Review {
    fn matches(&self, recipient: &Recipient, body: &str) -> bool {
        self.recipient == *recipient && self.body == body
    }
}

fn saved(env: &Environment, scope: Id) -> impl Iterator<Item = &Relation> {
    env.relations
        .iter()
        .filter(move |r| r.home == scope && r.kind == RelationKind::Cites && r.binding.is_some())
}

fn shared(env: &Environment, relation: &Relation) -> bool {
    env.members
        .iter()
        .any(|m| m.scope == relation.home && m.item == relation.id)
}

fn origin_name(env: &Environment, item: Id) -> String {
    env.items
        .iter()
        .find(|it| it.id == item)
        .map(|it| format!("工作「{}」", it.title))
        .or_else(|| {
            env.scopes
                .iter()
                .find(|s| s.id == item)
                .map(|s| format!("范围「{}」", s.name))
        })
        .unwrap_or_else(|| format!("对象 {item}"))
}

impl Sources {
    fn can_cite(&self) -> bool {
        self.reading.as_ref().is_some_and(|r| r.resource.can_pin())
            && self
                .origin
                .as_ref()
                .zip(self.access.as_ref())
                .is_some_and(|(origin, access)| origin.vault != access.base.root)
    }

    fn forget_page(&mut self) {
        self.origin = None;
        self.readable = false;
        self.rows.clear();
        self.reading = None;
        self.page = WindowPage::default();
        self.omitted = 0;
        self.next = None;
        self.index = 0;
    }

    fn accepts(&self, current: Option<&Access>, ticket: Id) -> bool {
        current.is_some() && self.access.as_ref() == current && self.request == Some(ticket)
    }

    pub(super) fn composing(&self) -> bool {
        matches!(self.screen, Screen::Compose(_))
    }

    pub(super) fn loading(&self) -> bool {
        matches!(self.screen, Screen::Busy(_))
    }

    fn can_ask(&self) -> bool {
        self.reading.as_ref().is_some_and(|r| r.resource.can_ask())
    }

    fn links(&self) -> bool {
        self.saved || matches!(self.screen, Screen::Replace)
    }

    fn clear(&mut self, reason: impl Into<String>) {
        *self = Self {
            access: self.access.take(),
            notice: Some(reason.into()),
            ..Default::default()
        };
    }
    fn show(&mut self, screen: Screen) {
        if matches!(screen, Screen::List) {
            self.reading = None;
            if self.saved {
                self.origin = None;
            }
        }
        self.screen = screen;
        self.notice = None;
        self.scroll = ScrollHandle::new();
    }
}

// The reader cannot write the workspace. A confirmed change goes through
// the ordinary desk writer with the user's original, unrevised cursor.
enum Read {
    Discover,
    List(WindowPage),
    Open(Resource),
    Check(Address),
    Preview(Reading, String),
    Ask(Resource, Review),
}
enum Loaded {
    Providers(Vec<Provider>),
    Rows(WindowPage, ResourcePage, VaultIdentity, bool),
    Body(Reading, usize, VaultIdentity),
    State(String),
    Send(Review),
    Answer(String),
}

fn check_current(desk: &Desk, providers: &[Provider]) -> Result<()> {
    ensure!(
        desk.environment_if_current()?.is_some(),
        "工作区已变化，请刷新。"
    );
    ensure!(
        desk.sources()? == providers,
        "来源配置或授权已变更，请刷新。"
    );
    Ok(())
}

// The menu is a private routing table. Never send a saved object id to
// unrelated services, even to find out whether they recognize it.
fn route(
    candidates: impl Iterator<Item = Option<Id>>,
    active: usize,
    vault: Id,
) -> std::result::Result<usize, &'static str> {
    let mut found = None;
    let mut multiple = false;
    for (index, hint) in candidates.enumerate() {
        if hint == Some(vault) {
            if index == active {
                return Ok(index);
            }
            multiple |= found.replace(index).is_some();
        }
    }
    if multiple {
        return Err("同一库有多个连接。请先在资料页选择账号，再打开引用。");
    }
    found.ok_or("本机尚未连接这条引用所属的库，原引用已保留。")
}

impl Read {
    fn run(
        self,
        desk: &Desk,
        providers: &[Provider],
        active: usize,
        origin: Option<VaultIdentity>,
    ) -> Result<Loaded> {
        if matches!(self, Self::Discover) {
            ensure!(desk.environment_if_current()?.is_some(), "当前范围已变化。");
            return Ok(Loaded::Providers(desk.sources()?));
        }
        check_current(desk, providers)?;
        let index = if let Self::Check(address) = &self {
            match route(
                providers.iter().map(Provider::expected_vault),
                active,
                address.binding.vault,
            ) {
                Ok(index) => index,
                Err(notice) => return Ok(Loaded::State(notice.into())),
            }
        } else {
            active
        };
        let provider = providers.get(index).context("请重新选择来源。")?;
        let vault = provider.open(desk)?;
        let identity = vault.identity()?;
        if !matches!(self, Self::List(_) | Self::Check(_)) {
            ensure!(
                Some(&identity) == origin.as_ref(),
                "来源身份已变化，请重新核对。"
            );
        }
        let read = |resource: Resource| -> Result<Loaded> {
            vault.operations()?.text.require()?;
            let text = resource.read_text()?;
            Ok(Loaded::Body(Reading { resource, text }, index, identity))
        };
        let loaded = match self {
            Self::Discover => unreachable!(),
            Self::List(page) => {
                let ops = vault.operations()?;
                match ops.catalog {
                    Ability::Available(catalog) => Loaded::Rows(
                        page,
                        catalog.resources(page)?,
                        identity,
                        ops.text.require().is_ok(),
                    ),
                    Ability::Denied => {
                        Loaded::State("没有当前来源的目录权限。仍可查看本范围获准的引用。".into())
                    }
                    Ability::Unsupported => Loaded::State("此来源不提供资料目录。".into()),
                }
            }
            Self::Open(resource) => read(resource)?,
            Self::Check(address) => {
                let resolved = match address.check_origin(identity.vault, identity.epoch) {
                    Some(state) => state,
                    None => vault.resolve(&address)?,
                };
                match resolved {
                    Resolution::Resource(resource) => read(resource)?,
                    Resolution::WorkItem(_) => Loaded::State("已核对目标工作。".into()),
                    Resolution::Scope(_) => Loaded::State("已核对目标范围。".into()),
                    Resolution::OtherVault => {
                        Loaded::State("来源身份不匹配，原引用已保留。".into())
                    }
                    Resolution::EpochChanged => {
                        Loaded::State("来源已重建，请重新选择资料并替换引用。".into())
                    }
                    Resolution::Changed => {
                        Loaded::State("资料版本已变化，原引用未改动。请核对后替换。".into())
                    }
                    Resolution::Unavailable => {
                        Loaded::State("当前无法读取，可能已撤权或资料不可见。".into())
                    }
                    Resolution::Incomplete => {
                        Loaded::State("本次检索范围有限，尚未找到目标。".into())
                    }
                }
            }
            Self::Preview(reading, question) => {
                let turn = desk.review_for_agent(&reading.resource)?;
                ensure!(turn.text() == reading.text, "资料已变化，请重新打开。");
                Loaded::Send(Review {
                    recipient: Recipient::new(turn.agent_name(), turn.model(), turn.endpoint()),
                    question,
                    body: reading.text,
                })
            }
            Self::Ask(resource, review) => {
                let turn = desk.review_for_agent(&resource)?;
                let now = Recipient::new(turn.agent_name(), turn.model(), turn.endpoint());
                ensure!(
                    review.matches(&now, turn.text()),
                    "接收方或正文已变更，未发送。"
                );
                let answer = turn.ask(&review.question)?;
                ensure!(
                    resource.read_text()? == review.body,
                    "已发送，资料或授权已变化，已隐藏回复。"
                );
                Loaded::Answer(answer)
            }
        };
        check_current(desk, providers)?;
        Ok(loaded)
    }
}

impl Workbench {
    fn source_access(&self) -> Option<Access> {
        if self.page != Page::Scopes
            || self.room.tab != Tab::Sources
            || self.read_denied
            || self.offline.is_some()
            || self.settings.is_some()
        {
            return None;
        }
        let env = self.room.visible_env(&self.shown)?;
        let scope = self.shown.scope;
        env.scopes.iter().any(|s| s.id == scope).then(|| Access {
            base: env.cursor.clone(),
            scope,
            user: self.shown.user_id(),
            session: self.shown.session_id(),
            inventory: self.room.load,
        })
    }

    pub(in crate::desk) fn guard_sources(&mut self) {
        if self.room.sources.access.is_some() && self.source_access() != self.room.sources.access {
            self.room.sources = Sources::default();
        }
    }

    pub(super) fn prepare_sources(&mut self, cx: &mut Context<Self>) {
        self.guard_sources();
        if self.room.sources.access.is_none()
            && let Some(access) = self.source_access()
        {
            self.room.sources.access = Some(access);
            self.fetch_source(Read::Discover, cx);
        }
    }

    fn fetch_source(&mut self, job: Read, cx: &mut Context<Self>) {
        let Some(access) = self.source_access() else {
            return;
        };
        let state = &mut self.room.sources;
        if state.access.as_ref() != Some(&access) {
            return;
        }
        let providers = state.providers.clone();
        let index = state.active;
        let origin = state.origin;
        if matches!(job, Read::List(_)) {
            state.forget_page();
        }
        let ticket = Id::new_v4();
        state.request = Some(ticket);
        let failure = match job {
            Read::Ask(..) => "未取得可显示的回复。请求可能已发出，请勿自动重试。",
            Read::Preview(..) => "无法预览，尚未发送。请检查 Agent、取材权限及正文版本后刷新。",
            Read::Discover => "无法加载连接，请检查当前账号的来源配置及权限后刷新。",
            _ => "无法读取来源。请核对连接、权限及版本后刷新。",
        };
        state.show(Screen::Busy(match job {
            Read::Discover => "正在读取设备来源…",
            Read::List(_) => "正在加载目录…",
            Read::Open(_) => "正在读取正文…",
            Read::Preview(..) => "正在核对接收方和正文，尚未发送…",
            Read::Ask(..) => "正在等待回复，请勿重复发送…",
            _ => "正在核对引用…",
        }));
        let desk = self.shown.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { job.run(&desk, &providers, index, origin) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let access = app.source_access();
                let state = &mut app.room.sources;
                if !state.accepts(access.as_ref(), ticket) {
                    return;
                }
                match result {
                    Err(_) => state.clear(failure),
                    Ok(Loaded::Providers(providers)) => {
                        state.providers = providers;
                        state.show(Screen::List);
                        if !state.providers.is_empty() {
                            app.fetch_source(Read::List(WindowPage::default()), cx);
                            cx.notify();
                            return;
                        }
                    }
                    Ok(Loaded::Rows(page, rows, origin, readable)) => {
                        state.origin = Some(origin);
                        state.readable = readable;
                        state.page = page;
                        state.rows = rows.resources;
                        state.omitted = rows.omitted;
                        state.next = rows.next;
                        state.index = 0;
                        state.show(Screen::List);
                    }
                    Ok(Loaded::Body(reading, index, origin)) => {
                        state.origin = Some(origin);
                        state.active = index;
                        state.reading = Some(reading);
                        state.show(Screen::Read);
                    }
                    Ok(Loaded::State(message)) => {
                        state.show(Screen::List);
                        state.notice = Some(message);
                    }
                    Ok(Loaded::Send(review)) => state.show(Screen::Preview(review)),
                    Ok(Loaded::Answer(answer)) => state.show(Screen::Answer(answer)),
                }
                if state.request.is_some() {
                    app.watch_source(ticket, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
