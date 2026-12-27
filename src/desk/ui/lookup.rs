//! Read-only search. There is no command or composer path from this module.
//! A query owns one checked projection and only retains matching excerpts.
use super::*;
use mcbtodo_client::desk::{
    Environment,
    environment::{Coverage, Material},
};
use unicode_normalization::UnicodeNormalization;

const PAGE: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Target {
    Work(Id),
    #[cfg(feature = "inbox")]
    Inbox(Id),
    Resource(Id),
    Plan(Id),
    #[cfg(feature = "team")]
    Run {
        home: Id,
        item: Id,
        run: Id,
    },
}

impl Target {
    fn label(self) -> &'static str {
        match self {
            Self::Work(_) => "工作",
            #[cfg(feature = "inbox")]
            Self::Inbox(_) => "收件",
            Self::Resource(_) => "资料",
            Self::Plan(_) => "计划",
            #[cfg(feature = "team")]
            Self::Run { .. } => "执行记录",
        }
    }
    fn group(self) -> (u8, Icon) {
        match self {
            Self::Work(_) => (0, Icon::Calendar),
            #[cfg(feature = "team")]
            Self::Run { .. } => (1, Icon::Clock),
            Self::Resource(_) => (2, Icon::Book),
            #[cfg(feature = "inbox")]
            Self::Inbox(_) => (3, Icon::Inbox),
            Self::Plan(_) => (4, Icon::Plan),
        }
    }
    fn id(self) -> Id {
        match self {
            Self::Work(id) | Self::Resource(id) | Self::Plan(id) => id,
            #[cfg(feature = "inbox")]
            Self::Inbox(id) => id,
            #[cfg(feature = "team")]
            Self::Run { run, .. } => run,
        }
    }
}

#[derive(Debug, Clone)]
struct Hit {
    target: Target,
    title: String,
    note: String,
    rank: u8,
}

fn fold(text: &str) -> String {
    text.nfkc().flat_map(char::to_lowercase).collect()
}

fn rank(q: &str, id: Id, title: &str) -> Option<u8> {
    if q.is_empty() {
        return Some(5);
    }
    let key = id.to_string();
    let number = q.strip_prefix('#').unwrap_or(q);
    // Lists use the variable end of the UUID. Earlier versions and resource
    // references show a prefix. Preserve every collision as its own target.
    if number == key
        || (number.len() == 8 && key.starts_with(number))
        || (number.len() == 4 && key.ends_with(number))
    {
        return Some(0);
    }
    let title = fold(title);
    if title == q {
        return Some(1);
    }
    if title.starts_with(q)
        || q.strip_prefix('#')
            .is_some_and(|s| !s.is_empty() && key.starts_with(s))
    {
        return Some(2);
    }
    if title.contains(q) {
        return Some(3);
    }
    let mut text = title.chars();
    q.chars().all(|c| text.any(|v| v == c)).then_some(4)
}

#[derive(Default)]
struct Continuations([bool; 5]);

impl Continuations {
    fn any(&self) -> bool {
        self.0.contains(&true)
    }

    // Only expand at the end of a truncated group. A different source may
    // have a continuation even though this group's last hit is complete.
    fn after(&self, hits: &[Hit], i: usize) -> bool {
        let Some(hit) = hits.get(i) else {
            return false;
        };
        let group = hit.target.group().0;
        self.0[group as usize] && hits.get(i + 1).is_none_or(|h| h.target.group().0 != group)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LookupPart {
    Results,
    Coverage,
    More,
}

impl LookupPart {
    fn cycle(self, reverse: bool, more: bool) -> Self {
        use LookupPart::*;
        match (self, reverse) {
            (Results, true) | (Coverage, false) if more => More,
            (Results, _) | (More, true) => Coverage,
            (Coverage, _) | (More, false) => Results,
        }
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
    hits.sort_by_key(|h| (h.rank, h.target));
    let mut groups = [0usize; 5];
    hits.retain(|h| {
        let count = &mut groups[h.target.group().0 as usize];
        *count += 1;
        *count <= limit
    });
    // Keep the best match first, then group by source. The per-source cap
    // must be applied *after* ranking or a later exact match could disappear.
    let mut best = [u8::MAX; 5];
    for h in &hits {
        let g = h.target.group().0 as usize;
        best[g] = best[g].min(h.rank);
    }
    hits.sort_by_key(|h| {
        let g = h.target.group().0;
        (best[g as usize], g)
    });
    (hits, Continuations(groups.map(|n| n > limit)))
}

// Work in scalar boundaries even when a query matches a composed form.
// Preserve original spelling when possible and never return the whole source.
fn excerpt(text: &str, q: &str) -> Option<String> {
    if text.is_empty() || q.is_empty() {
        return None;
    }
    let normalized;
    let (source, pos) = if let Some(n) = text.find(q) {
        (text, n)
    } else {
        normalized = fold(text);
        (normalized.as_str(), normalized.find(q)?)
    };
    let prefix = &source[..pos];
    let start = prefix.char_indices().rev().nth(10).map_or(0, |(n, _)| n);
    let end = source[start..]
        .char_indices()
        .nth(52)
        .map_or(source.len(), |(n, _)| start + n);
    let excerpt = source[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    Some(format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        excerpt,
        if end < source.len() { "…" } else { "" }
    ))
}

#[derive(Default)]
struct Documents {
    titles: Vec<(Id, String)>,
    excerpts: HashMap<Target, String>,
    scanned: bool,
}
fn coverage_text(c: &Coverage) -> String {
    let mut text = format!(
        "正文 {}/{} · 计划明细 {}/{}",
        c.bodies,
        c.documents,
        c.plans,
        c.plans + c.skipped_plans
    );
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
    if c.skipped_plans > 0 {
        text.push_str(&format!(" · {} 份计划仅摘要", c.skipped_plans));
    }
    text
}

struct Sources {
    desk: Arc<Desk>,
    docs: Documents,
    #[cfg(feature = "team")]
    actors: HashMap<Id, String>,
    #[cfg(feature = "inbox")]
    inbox: Vec<(Id, String)>,
}

impl Sources {
    #[cfg(feature = "team")]
    fn actor(&self, person: &mcbtodo_client::desk::Performer, by: Option<Id>) -> String {
        use mcbtodo_client::desk::Performer;
        let user = self.desk.user_id();
        let actor = team::actor(person, by, user);
        match actor {
            Performer::Me => format!("我 · {}", self.desk.user_name()),
            Performer::Member(id) if self.actors.contains_key(&id) => self.actors[&id].clone(),
            _ => team::label(&actor),
        }
    }

    fn full_text(
        &mut self,
        query: &str,
        cancelled: impl Fn() -> bool,
    ) -> anyhow::Result<(Environment, String)> {
        let q = fold(query.trim());
        let mut docs = Documents {
            scanned: true,
            ..Default::default()
        };
        let (env, coverage) = self.desk.scan_materials(cancelled, |source| match source {
            Material::Document { id, title, text } => {
                let name = title
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("资料 · {:.8}", id.to_string()));
                docs.titles.push((id, name));
                if let Some(hit) = text.and_then(|s| excerpt(s, &q)) {
                    docs.excerpts.insert(Target::Resource(id), hit);
                }
            }
            Material::Plan(p) => {
                let hit = p
                    .rows
                    .iter()
                    .flat_map(|row| [&row.title, &row.before, &row.after])
                    .find_map(|s| excerpt(s, &q))
                    .or_else(|| {
                        p.conflicts
                            .iter()
                            .find_map(|c| excerpt(&crate::plan_feedback::conflict_label(c, p), &q))
                    })
                    .or_else(|| {
                        p.issues.iter().find_map(|i| {
                            excerpt(&crate::plan_feedback::issue_label(i, p, false), &q)
                        })
                    });
                if let Some(hit) = hit {
                    docs.excerpts.insert(Target::Plan(p.id), hit);
                }
            }
        })?;
        self.docs = docs;
        let mut status = coverage_text(&coverage);
        #[cfg(feature = "inbox")]
        {
            self.inbox = agenda::inbox_indices(&env, self.desk.scope)
                .into_iter()
                .map(|i| {
                    let item = &env.items[i];
                    (item.id, item.title.clone())
                })
                .collect();
            status.push_str(&format!(" · 收件 {}", self.inbox.len()));
        }
        status.push_str(&format!(
            " · 工作 {}",
            self.desk.view.rows.iter().filter(|r| !r.item.inbox).count()
        ));
        #[cfg(feature = "team")]
        status.push_str(" · 可见执行与意见");
        Ok((env, status))
    }

    fn scan(self, query: &str, limit: usize) -> (Vec<Hit>, Continuations) {
        let q = fold(query.trim());
        let mut hits = Vec::new();
        let mut add = |target: Target, title: &str, note: &str, context: &[&str]| {
            let title_rank = rank(&q, target.id(), title);
            let fragment = self
                .docs
                .excerpts
                .get(&target)
                .cloned()
                .or_else(|| context.iter().find_map(|s| excerpt(s, &q)));
            if let Some(rank) = title_rank.or_else(|| fragment.as_ref().map(|_| 5)) {
                let note = match fragment {
                    Some(part) if !note.contains(&part) => format!("{note}  ·  {part}"),
                    _ => note.to_owned(),
                };
                hits.push(Hit {
                    rank,
                    target,
                    title: title.to_owned(),
                    note,
                });
            }
        };
        for row in &self.desk.view.rows {
            let item = &row.item;
            if item.inbox {
                continue;
            }
            #[cfg(feature = "team")]
            let actor = item
                .execution
                .assignment
                .executor
                .as_ref()
                .map(|who| self.actor(who, item.execution.assigned_by))
                .unwrap_or_default();
            #[cfg(not(feature = "team"))]
            let actor = String::new();
            let state = inspect::status(row).0;
            let note = if actor.is_empty() {
                state.to_owned()
            } else {
                format!("{state} · {actor}")
            };
            let home = agenda::scope_name(&self.desk, item.home);
            add(
                Target::Work(item.id),
                &item.title,
                &format!("{home} / {note}"),
                &[&actor],
            );
            #[cfg(feature = "team")]
            if !q.is_empty() {
                for (index, run) in item.execution.runs.iter().enumerate() {
                    let actor = self.actor(&run.executor, Some(run.assigned_by));
                    add(
                        Target::Run {
                            home: item.home,
                            item: item.id,
                            run: run.id,
                        },
                        &item.title,
                        &format!(
                            "第 {} 次 · {} · {actor} · 工作 {:.8}",
                            index + 1,
                            team::status(run.status),
                            item.id.to_string()
                        ),
                        &[&run.result, &run.feedback, &actor],
                    );
                }
            }
        }
        for p in &self.desk.plans {
            let name = p
                .first_selected
                .as_ref()
                .map(|h| h.title.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&p.source);
            let summary = format!(
                "计划摘要 · {} · 已选 {}/{} 项",
                plan_status(p.status, false),
                p.selected,
                p.total
            );
            add(Target::Plan(p.id), name, &summary, &[&p.source, &summary]);
        }
        for (id, title) in self.docs.titles {
            if self.docs.scanned && self.docs.excerpts.contains_key(&Target::Resource(id)) {
                add(Target::Resource(id), &title, "当前正文", &[]);
            } else {
                add(Target::Resource(id), &title, "标题与编号", &[]);
            }
        }
        #[cfg(feature = "inbox")]
        for (id, title) in self.inbox {
            add(Target::Inbox(id), &title, "待整理", &[]);
        }
        page(hits, limit)
    }
}

pub(in crate::desk) struct Lookup {
    input: Entity<InputState>,
    focus: Option<FocusHandle>,
    seen: Observation,
    generation: u64,
    pending: bool,
    query: String,
    limit: usize,
    hits: Vec<Hit>,
    more: Continuations,
    part: LookupPart,
    selected: usize,
    scroll: ScrollHandle,
    show_coverage: bool,
    coverage: String,
    worker: Option<gpui_kit::Task<()>>,
    live: Arc<()>,
    warning: Option<&'static str>,
}

impl Workbench {
    pub(super) fn open_lookup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.enabled(Task::Find)
            || self.lookup.is_some()
            || self.settings.is_some()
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
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("查找工作、正文、计划或编号"));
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
            generation: 0,
            pending: false,
            query: String::new(),
            limit: PAGE,
            hits: Vec::new(),
            selected: 0,
            scroll: Default::default(),
            show_coverage: false,
            more: Continuations::default(),
            part: LookupPart::Results,
            coverage: String::new(),
            worker: None,
            live: Arc::new(()),
            warning: None,
        });
        self.query_lookup(Request::Search, cx);
        input.update(cx, |s, cx| s.focus(w, cx));
    }

    fn query_lookup(&mut self, request: Request, cx: &mut Context<Self>) {
        if self.lookup.is_none() {
            return;
        }
        let mut sources = Sources {
            desk: self.shown.clone(),
            docs: Documents {
                titles: self.resource_titles(),
                ..Default::default()
            },
            #[cfg(feature = "team")]
            actors: self
                .members
                .rows(&self.shown)
                .unwrap_or_default()
                .iter()
                .map(|m| {
                    (
                        m.id,
                        self.members
                            .label(&self.shown, &mcbtodo_client::desk::Performer::Member(m.id)),
                    )
                })
                .collect(),
            #[cfg(feature = "inbox")]
            inbox: self.inbox_rows().unwrap_or_default(),
        };
        #[cfg(feature = "inbox")]
        let load_mail = self.room.visible_env(&self.shown).is_none();
        let p = self.lookup.as_mut().unwrap();
        let input = p.input.clone();
        let query = input.read(cx).value().to_string();
        p.coverage = if query.trim().is_empty() {
            "输入关键词后查找本范围可读正文和计划明细".into()
        } else {
            "正在核对权限、资料修订和计划明细…".into()
        };
        p.live = Arc::new(());
        let live = Arc::downgrade(&p.live);
        p.query.clone_from(&query);
        let more = request != Request::Search;
        let old = more
            .then(|| p.hits.get(p.selected).map(|h| h.target))
            .flatten();
        if more {
            p.limit = p.limit.saturating_add(PAGE)
        } else {
            p.limit = PAGE;
            p.selected = 0;
            p.scroll.scroll_to_item(0);
        }
        if !more {
            p.hits.clear();
        }
        p.part = LookupPart::Results;
        p.warning = None;
        p.more = Continuations::default();
        p.pending = true;
        p.generation += 1;
        let generation = p.generation;
        let limit = p.limit;
        cx.notify();
        p.worker = Some(cx.spawn(async move |this, cx| {
            // Dropping the previous task cancels queued work during typing.
            if !query.is_empty() {
                cx.background_executor()
                    .timer(Duration::from_millis(45))
                    .await;
            }
            let result = cx
                .background_spawn(async move {
                    let inventory = if query.trim().is_empty() {
                        None
                    } else {
                        let (env, status) =
                            sources.full_text(&query, || live.strong_count() == 0)?;
                        // A lookup can populate the room before its normal refresh.
                        // Load the device's source index on the same worker.
                        #[cfg(feature = "inbox")]
                        let mail = load_mail.then(|| MailState::load(&sources.desk, &env));
                        #[cfg(not(feature = "inbox"))]
                        let mail = ();
                        Some((env, status, mail))
                    };
                    Ok::<_, anyhow::Error>((inventory, sources.scan(&query, limit)))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(p) = &mut app.lookup else {
                    return;
                };
                if p.input != input
                    || generation != p.generation
                    || app.read_denied
                    || p.seen != Observation::capture(&app.shown)
                {
                    return;
                }
                let Ok((inventory, (hits, more))) = result else {
                    p.hits.clear();
                    p.pending = false;
                    p.coverage = "本次无法核对资料和权限".into();
                    p.warning = Some("请刷新工作区后重新查找。");
                    cx.notify();
                    return;
                };
                p.selected = next_hit(&hits, old, request);
                p.hits = hits;
                p.pending = false;
                p.more = more;
                p.scroll.scroll_to_item(p.selected);
                if let Some((env, status, _mail)) = inventory {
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
        if let Some(p) = self.lookup.take() {
            w.focus(p.focus.as_ref().unwrap_or(&self.focus), cx);
            cx.notify();
        }
    }

    fn cycle_lookup(&mut self, reverse: bool, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.lookup
            && !p.pending
            && !p.input.read(cx).is_composing()
        {
            p.part = p.part.cycle(reverse, p.more.any());
            cx.notify();
        }
    }

    fn step_hit(&mut self, step: isize, cx: &mut Context<Self>) {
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

    fn visit_hit(
        &mut self,
        clicked: Option<(u64, Target)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = &self.lookup else {
            return;
        };
        if p.pending
            || p.input.read(cx).is_composing()
            || p.input.read(cx).value().as_ref() != p.query
        {
            return;
        }
        if clicked.is_none() {
            match p.part {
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
        let desk = &self.shown;
        let current = p.seen == Observation::capture(desk)
            && self.enabled(Task::Find)
            && !self.read_denied
            && match target {
                Target::Work(id) => desk
                    .view
                    .rows
                    .iter()
                    .any(|r| r.item.id == id && !r.item.inbox),
                Target::Plan(id) => desk.plans.iter().any(|p| p.id == id),
                Target::Resource(id) => self.resource_titles().iter().any(|r| r.0 == id),
                #[cfg(feature = "inbox")]
                Target::Inbox(id) => self
                    .inbox_rows()
                    .is_some_and(|v| v.iter().any(|r| r.0 == id)),
                #[cfg(feature = "team")]
                Target::Run { home, item, run } => desk.view.rows.iter().any(|r| {
                    r.item.id == item
                        && r.item.home == home
                        && r.item.execution.runs.iter().any(|v| v.id == run)
                }),
            };
        if !current || desk.confirm {
            self.lookup.as_mut().unwrap().warning = Some(if desk.confirm {
                "请先退出原计划确认，再打开查找结果。"
            } else {
                "记录已变化，请重新查找。"
            });
            cx.notify();
            return;
        }
        self.close_lookup(w, cx);
        match target {
            Target::Work(id) => self.inspect_visible_work(id, w, cx),
            Target::Plan(id) => self.open_plan(id, w, cx),
            Target::Resource(id) => self.open_resource(id, w, cx),
            #[cfg(feature = "inbox")]
            Target::Inbox(id) => self.open_inbox(Some(id), w, cx),
            #[cfg(feature = "team")]
            Target::Run { home, item, run } => self.open_run(home, item, run, w, cx),
        }
    }
}

mod render;
#[cfg(test)]
mod tests;
