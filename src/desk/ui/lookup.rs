//! Local results stay in this window. Only a separate explicit action can open AI review.
//! A query owns one checked projection and only retains matching excerpts.
use super::materials::SearchSource;
use super::*;
use crate::search::Query;
use mcbtodo_client::desk::{
    Environment,
    environment::{Coverage, Material},
};

const PAGE: usize = 8;
pub(super) const MAX_SOURCES: usize = 6;
const GROUPS: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Target {
    Work(Id),
    #[cfg(feature = "inbox")]
    Inbox(Id),
    Resource(Id),
    Plan(Id, Id),
    Scope(Id),
    Chat(Id, Id),
    Page(Place),
    Setting(&'static str),
    #[cfg(feature = "team")]
    Run {
        home: Id,
        item: Id,
        run: Id,
    },
}

impl Target {
    fn group(self) -> (u8, Icon, &'static str) {
        match self {
            Self::Work(_) => (0, Icon::Calendar, "工作"),
            #[cfg(feature = "team")]
            Self::Run { .. } => (1, Icon::Clock, "执行记录"),
            Self::Resource(_) => (2, Icon::Book, "资料"),
            #[cfg(feature = "inbox")]
            Self::Inbox(_) => (3, Icon::Inbox, "收件"),
            Self::Plan(..) => (4, Icon::Plan, "计划"),
            Self::Scope(_) => (5, Icon::Scope, "范围和项目"),
            Self::Chat(..) => (6, Icon::Chat, "会话"),
            Self::Page(_) => (7, Icon::Pane, "页面"),
            Self::Setting(_) => (8, Icon::Settings, "设置"),
        }
    }
    fn id(self) -> Option<Id> {
        match self {
            Self::Work(id)
            | Self::Resource(id)
            | Self::Plan(_, id)
            | Self::Scope(id)
            | Self::Chat(_, id) => Some(id),
            Self::Page(_) | Self::Setting(_) => None,
            #[cfg(feature = "inbox")]
            Self::Inbox(id) => Some(id),
            #[cfg(feature = "team")]
            Self::Run { run, .. } => Some(run),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Passage {
    revision: Id,
    line: usize,
    count: usize,
}

#[derive(Debug, Clone)]
struct Hit {
    passage: Option<Passage>,
    target: Target,
    title: String,
    note: String,
    rank: u8,
}

#[derive(Default)]
struct Continuations(Vec<Hit>);

impl Continuations {
    fn any(&self) -> bool {
        !self.0.is_empty()
    }

    // Only expand at the end of a truncated group. A different source may
    // have a continuation even though this group's last hit is complete.
    fn after(&self, hits: &[Hit], i: usize) -> bool {
        let Some(hit) = hits.get(i) else {
            return false;
        };
        let group = hit.target.group().0;
        hits.get(i + 1).is_none_or(|h| h.target.group().0 != group)
            && self.0.iter().any(|h| h.target.group().0 == group)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LookupPart {
    Results,
    Coverage,
    More,
    Include,
    Ask,
}

impl LookupPart {
    fn cycle(self, reverse: bool, more: bool, source: bool, ask: bool) -> Self {
        use LookupPart::*;
        let parts = [Results, Include, Ask, Coverage, More];
        let index = parts.iter().position(|&p| p == self).unwrap_or_default();
        let step = if reverse { parts.len() - 1 } else { 1 };
        (1..=parts.len())
            .map(|n| parts[(index + n * step) % parts.len()])
            .find(|p| match p {
                More => more,
                Include => source,
                Ask => ask,
                _ => true,
            })
            .unwrap_or(Results)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    Search,
    Expand,
    Advance,
}

fn next_hit(hits: &[Hit], old: Option<Target>, request: Request) -> usize {
    let Some(n) = old.and_then(|t| hits.iter().position(|h| h.target == t)) else {
        return 0;
    };
    if request == Request::Advance && n + 1 < hits.len() {
        n + 1
    } else {
        n
    }
}

// One busy source must not bury all matching objects of other types.
fn page(mut hits: Vec<Hit>, limit: usize) -> (Vec<Hit>, Continuations) {
    // Keep equal groups contiguous and limit only after ranking. A later
    // exact match must beat the first page of approximate matches.
    let mut best = [u8::MAX; GROUPS];
    for h in &hits {
        let g = h.target.group().0 as usize;
        best[g] = best[g].min(h.rank);
    }
    hits.sort_unstable_by_key(|h| {
        let g = h.target.group().0;
        (best[g as usize], g, h.rank, h.target)
    });
    let mut counts = [0; GROUPS];
    let (shown, waiting) = hits.into_iter().partition(|h| {
        let n = &mut counts[h.target.group().0 as usize];
        *n += 1;
        *n <= limit
    });
    (shown, Continuations(waiting))
}

fn coverage_text(c: &Coverage, branch_docs: bool) -> String {
    let mut text = format!("正文 {}/{}", c.bodies, c.documents);
    if !branch_docs {
        text.push_str(&format!(
            " · 计划明细 {}/{}",
            c.plans,
            c.plans + c.skipped_plans
        ));
    }
    if c.notes_denied {
        text.push_str(" · 未授权范围说明");
    }
    if c.omitted > 0 {
        text.push_str(&format!(" · 另有 {} 份超出范围说明上限", c.omitted));
    }
    if c.documents > c.bodies {
        text.push_str(&format!(
            " · {} 份仅标题或编号（预算、格式或读取失败）",
            c.documents - c.bodies
        ));
    }
    if !branch_docs && c.skipped_plans > 0 {
        text.push_str(&format!(" · {} 份计划仅摘要", c.skipped_plans));
    }
    text
}

mod index;
use index::{Choice, Sources};
mod routes;
pub(in crate::desk) use routes::LookupJump;
use routes::Place;

pub(in crate::desk) struct Lookup {
    input: Entity<InputState>,
    focus: Option<FocusHandle>,
    seen: Observation,
    generation: Id,
    pending: bool,
    query: String,
    limit: usize,
    hits: Vec<Hit>,
    more: Continuations,
    part: LookupPart,
    selected: usize,
    chosen: Vec<SearchSource>,
    pub(super) answer: Option<Box<chat::answers::Search>>,
    scroll: ScrollHandle,
    branch_docs: bool,
    show_coverage: bool,
    coverage: String,
    partial: bool,
    sources: HashMap<Target, Choice>,
    worker: Option<gpui_kit::Task<()>>,
    live: Arc<()>,
    warning: Option<&'static str>,
}

impl Lookup {
    fn invalidate(&mut self) {
        self.invalidate_with("请刷新工作区后重新查找。");
    }

    pub(super) fn invalidate_with(&mut self, message: &'static str) {
        self.pending = false;
        self.hits.clear();
        self.chosen.clear();
        self.answer = None;
        self.sources.clear();
        self.partial = false;
        self.selected = 0;
        self.more = Continuations::default();
        self.part = LookupPart::Results;
        self.coverage = "本次无法核对资料和权限".into();
        self.warning = Some(message);
    }

    fn source(&self, target: Target) -> Option<SearchSource> {
        match self.sources.get(&target)? {
            Choice::Ready(source) => Some(*source),
            _ => None,
        }
    }

    fn offers_ai(&self) -> bool {
        !self.branch_docs && cfg!(target_os = "linux") && !self.query.trim().is_empty()
    }

    fn can_ask(&self) -> bool {
        self.offers_ai() && !self.pending && self.warning.is_none()
    }
}

impl Workbench {
    /// Search results and citations share the same validated navigation path.
    pub(super) fn visit_citation(
        &mut self,
        source: SearchSource,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.lookup.as_ref() else {
            return;
        };
        let target = p
            .hits
            .iter()
            .find(|h| p.source(h.target) == Some(source))
            .map(|h| h.target);
        self.close_ai_search(cx);
        if let Some(target) = target {
            self.check_destination(target, w, cx)
        } else if let Some(p) = &mut self.lookup {
            p.invalidate();
            cx.notify();
        }
    }

    fn choose_source(&mut self, generation: Id, target: Target, cx: &mut Context<Self>) {
        let Some(p) = &self.lookup else { return };
        if generation != p.generation
            || !self.lookup_matches(&p.query, cx)
            || !p.can_ask()
            || self.ai_search_open()
        {
            return;
        }
        let Some(index) = p.hits.iter().position(|h| h.target == target) else {
            return;
        };
        let Some(source) = p.source(target) else {
            return;
        };
        let p = self.lookup.as_mut().unwrap();
        if let Some(old) = p.chosen.iter().position(|s| *s == source) {
            p.chosen.remove(old);
        } else if p.chosen.len() < MAX_SOURCES {
            p.chosen.push(source);
        }
        p.selected = index;
        p.part = LookupPart::Results;
        cx.notify();
    }
    fn ask_lookup(&mut self, generation: Id, cx: &mut Context<Self>) {
        let Some(p) = &self.lookup else { return };
        if p.generation != generation
            || !p.can_ask()
            || !self.lookup_matches(&p.query, cx)
            || self.ai_search_open()
        {
            return;
        }
        let query = p.query.clone();
        let chosen = p.chosen.clone();
        self.lookup.as_mut().unwrap().part = LookupPart::Results;
        self.open_ai_search(query, chosen, cx);
    }

    pub(in crate::desk::ui) fn lookup_matches(&self, query: &str, cx: &App) -> bool {
        self.lookup.as_ref().is_some_and(|p| {
            !self.read_denied
                && self.offline.is_none()
                && !p.pending
                && p.warning.is_none()
                && p.seen == Observation::capture(&self.shown)
                && p.query == query
                && !p.input.read(cx).is_composing()
                && p.input.read(cx).value().as_ref() == query
        })
    }

    pub(super) fn open_lookup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.enabled(Task::Find)
            || self.lookup.is_some()
            || self.read_denied
            || self.model_picker.is_some()
            || self.scope_picker
            || self.chat_rename.is_some()
        {
            return;
        }
        #[cfg(feature = "team")]
        if self.team_panel.editing() {
            return;
        }
        if self.panels.drawer {
            self.dismiss_drawer(w, cx);
        }
        let focus = w.focused(cx);
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("搜索工作、资料、会话或设置"));
        cx.subscribe_in(
            &input,
            w,
            |app: &mut Self, input, event: &InputEvent, w, cx| {
                if !app.lookup.as_ref().is_some_and(|p| p.input == *input)
                    || input.read(cx).is_composing()
                {
                    return;
                }
                match event {
                    InputEvent::Change => app.query_lookup(Request::Search, cx),
                    InputEvent::PressEnter { .. } if app.ai_search_open() => {
                        app.accept_ai_search(w, cx)
                    }
                    InputEvent::PressEnter { .. } => app.visit_hit(None, w, cx),
                    _ => {}
                }
            },
        )
        .detach();
        self.lookup = Some(Lookup {
            input: input.clone(),
            focus,
            seen: Observation::capture(&self.shown),
            generation: Id::nil(),
            pending: false,
            query: String::new(),
            limit: PAGE,
            hits: Vec::new(),
            selected: 0,
            chosen: vec![],
            answer: None,
            scroll: Default::default(),
            branch_docs: false,
            show_coverage: false,
            more: Continuations::default(),
            part: LookupPart::Results,
            coverage: String::new(),
            partial: false,
            sources: HashMap::new(),
            worker: None,
            live: Arc::new(()),
            warning: None,
        });
        self.query_lookup(Request::Search, cx);
        input.update(cx, |s, cx| s.focus(w, cx));
    }

    fn query_lookup(&mut self, request: Request, cx: &mut Context<Self>) {
        if request != Request::Search
            && !self.lookup.as_ref().is_some_and(|p| {
                p.more.any() && p.answer.is_none() && self.lookup_matches(&p.query, cx)
            })
        {
            return;
        }
        self.close_ai_search(cx);
        let mut sources = Sources::new(self.shown.clone());
        sources.local_models = self.searchable_local_models();
        #[cfg(feature = "inbox")]
        let load_mail = self.room.visible_env(&self.shown).is_none();
        let Some(p) = self.lookup.as_mut() else {
            return;
        };
        sources.branch_docs = p.branch_docs;
        let input = p.input.clone();
        let query = input.read(cx).value().to_string();
        p.live = Arc::new(());
        let live = Arc::downgrade(&p.live);
        p.query.clone_from(&query);
        let (old, resume) = if request == Request::Search {
            p.coverage = if p.branch_docs && query.trim().is_empty() {
                "输入关键词查找本范围及可见子范围的文档".into()
            } else if query.trim().is_empty() {
                "输入关键词查找所有可见范围".into()
            } else {
                "正在核对权限、范围和资料版本…".into()
            };
            p.limit = PAGE;
            p.selected = 0;
            p.scroll.scroll_to_item(0);
            p.partial = false;
            p.sources.clear();
            p.chosen.clear();
            p.hits.clear();
            (None, None)
        } else {
            let old = p.hits.get(p.selected).map(|h| h.target);
            p.limit = p.limit.saturating_add(PAGE);
            let hits = std::mem::take(&mut p.hits);
            (old, Some((hits, std::mem::take(&mut p.more.0))))
        };
        p.part = LookupPart::Results;
        p.warning = None;
        p.more = Continuations::default();
        p.pending = true;
        p.generation = Id::new_v4();
        let generation = p.generation;
        let limit = p.limit;
        cx.notify();
        p.worker = Some(cx.spawn(async move |this, cx| {
            // Dropping the previous task cancels queued work during typing.
            if resume.is_none() && !query.is_empty() {
                cx.background_executor()
                    .timer(Duration::from_millis(45))
                    .await;
            }
            let result = cx
                .background_spawn(async move {
                    // Page an already ranked result only after a fresh cursor
                    // and authorization check. Do not re-read the entire library.
                    if let Some((mut hits, more)) = resume {
                        sources.desk.environment()?;
                        hits.extend(more);
                        return Ok((None, page(hits, limit)));
                    }
                    let inventory = if query.trim().is_empty() {
                        if !sources.branch_docs {
                            sources.suggestions()?;
                        }
                        None
                    } else {
                        let (env, status, partial) =
                            sources.full_text(&query, || live.strong_count() == 0)?;
                        // A lookup can populate the room before its normal refresh.
                        // Load the device's source index on the same worker.
                        #[cfg(feature = "inbox")]
                        let mail = (load_mail && !sources.branch_docs)
                            .then(|| MailState::load(&sources.desk, &env));
                        #[cfg(not(feature = "inbox"))]
                        let mail = ();
                        Some((
                            env,
                            status,
                            partial,
                            std::mem::take(&mut sources.docs.options),
                            mail,
                        ))
                    };
                    Ok::<_, anyhow::Error>((inventory, sources.scan(&query, limit)))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(p) = &mut app.lookup else {
                    return;
                };
                if p.input != input || generation != p.generation {
                    return;
                }
                if app.read_denied
                    || app.offline.is_some()
                    || p.seen != Observation::capture(&app.shown)
                {
                    p.invalidate();
                    cx.notify();
                    return;
                }
                let Ok((inventory, (hits, more))) = result else {
                    p.invalidate();
                    cx.notify();
                    return;
                };
                p.selected = next_hit(&hits, old, request);
                p.hits = hits;
                p.pending = false;
                p.more = more;
                p.scroll.scroll_to_item(p.selected);
                if let Some((env, status, partial, options, _mail)) = inventory {
                    p.partial = partial;
                    if p.offers_ai() {
                        p.sources = options;
                    }
                    p.coverage = status;
                    if app.room.visible_env(&app.shown).is_none() {
                        app.room.accept_inventory(&app.shown, env);
                        #[cfg(feature = "inbox")]
                        if let Some((_, inbox)) = _mail {
                            app.update_inbox(inbox);
                        }
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(in crate::desk) fn close_lookup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.close_ai_search(cx);
        if let Some(p) = self.lookup.take() {
            w.focus(p.focus.as_ref().unwrap_or(&self.focus), cx);
            cx.notify();
        }
    }

    fn cycle_lookup(&mut self, reverse: bool, cx: &mut Context<Self>) {
        if self.ai_search_open() {
            self.cycle_ai_search(reverse, cx);
            return;
        }
        let can_choose = self.lookup.as_ref().is_some_and(|p| {
            p.can_ask()
                && p.hits
                    .get(p.selected)
                    .is_some_and(|h| p.source(h.target).is_some())
        });
        if let Some(p) = &mut self.lookup
            && !p.pending
            && !p.input.read(cx).is_composing()
        {
            p.part = p.part.cycle(reverse, p.more.any(), can_choose, p.can_ask());
            cx.notify();
        }
    }

    fn step_hit(&mut self, step: isize, cx: &mut Context<Self>) {
        if self.ai_search_open() {
            self.scroll_answer(step, cx);
            return;
        }
        if let Some(p) = &mut self.lookup
            && !p.input.read(cx).is_composing()
        {
            if p.pending {
                return;
            }
            p.part = LookupPart::Results;
            if step > 0 && p.more.after(&p.hits, p.selected) {
                self.query_lookup(Request::Advance, cx);
                return;
            }
            p.selected = p
                .selected
                .saturating_add_signed(step)
                .min(p.hits.len().saturating_sub(1));
            p.scroll.scroll_to_item(p.selected);
            cx.notify();
        }
    }

    fn visit_hit(&mut self, clicked: Option<(Id, Target)>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.lookup else {
            return;
        };
        if self.ai_search_open()
            || p.pending
            || p.input.read(cx).is_composing()
            || p.input.read(cx).value().as_ref() != p.query
        {
            return;
        }
        if clicked.is_none() {
            match p.part {
                LookupPart::Ask => return self.ask_lookup(p.generation, cx),
                LookupPart::Include => {
                    if let Some(hit) = p.hits.get(p.selected) {
                        self.choose_source(p.generation, hit.target, cx);
                    }
                    return;
                }
                LookupPart::Coverage => {
                    let p = self.lookup.as_mut().unwrap();
                    p.show_coverage = !p.show_coverage;
                    p.scroll.scroll_to_item(p.selected);
                    cx.notify();
                    return;
                }
                LookupPart::More if p.more.any() => return self.query_lookup(Request::Expand, cx),
                LookupPart::More => return,
                LookupPart::Results => {}
            }
        }
        let target = match clicked {
            Some((generation, t))
                if generation == p.generation && p.hits.iter().any(|h| h.target == t) =>
            {
                t
            }
            Some(_) => return,
            None => match p.hits.get(p.selected) {
                Some(h) => h.target,
                None => return,
            },
        };
        self.check_destination(target, w, cx);
    }
}

mod render;
#[cfg(test)]
mod tests;
