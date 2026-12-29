//! Membership only. Neither home ancestry nor dependencies imply membership.
use super::*;
use directory::label;

pub(super) fn group_inks() -> [u32; 4] {
    [
        colors().jade,
        colors().amber,
        colors().violet,
        colors().info,
    ]
}
pub(super) const MARK: [&str; 4] = ["■", "◆", "▲", "⬟"];
const LETTER: [&str; 4] = ["A", "B", "C", "D"];
type Set = BTreeSet<Id>;
type Table = [Set; 4];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Entry {
    Group(u8),
    Object(Id),
}

fn matrix_groups(t: &Table, grouped: bool) -> BTreeMap<u8, Vec<Id>> {
    let mut groups = BTreeMap::<u8, Vec<Id>>::new();
    for id in union(t, 4) {
        groups
            .entry(if grouped { bits(t, id) } else { 0 })
            .or_default()
            .push(id);
    }
    groups
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Lens {
    scopes: [Option<Id>; 4],
    pub trial: Option<Id>,
    pub pair: (usize, usize),
    op: Membership,
    exact: bool,
    grouped: bool,
    expanded: Option<u8>,
    group_focus: Option<u8>,
    pub detail: bool,
    pub options: bool,
    pub selected: Option<Id>,
    recursive: bool,
    reference_parent: Option<Id>,
    reference_scope: Option<Id>,
}

enum ReferenceRow {
    Heading(usize, Option<Id>, usize),
    Members(Option<Id>, Vec<Id>),
    Expand,
}

// Commands and rendering use the same visible canvas, including after a fold.
pub(super) fn canvas_width(width: f32, folded: bool) -> f32 {
    if width >= SPLIT_WIDTH && !folded {
        width - DETAIL_WIDTH
    } else {
        width
    }
}

fn reference_columns(width: f32) -> usize {
    ((width - 32. + 8.) / 198.).floor().max(1.) as usize
}

fn object_visible(env: &Environment, id: Id) -> bool {
    env.items.iter().any(|i| i.id == id)
        || env.resources.iter().any(|r| r.id == id)
        || env.scopes.iter().any(|s| s.id == id)
}

fn members(env: &Environment, s: Option<Id>) -> Set {
    env.members
        .iter()
        .filter(|m| Some(m.scope) == s)
        .map(|m| m.item)
        .collect()
}
pub(in crate::desk::ui) fn reachable(
    start: Id,
    edges: &[mcbtodo_client::model::workspace::Member],
) -> Set {
    let mut links = BTreeMap::<_, Vec<_>>::new();
    for m in edges {
        links.entry(m.scope).or_default().push(m.item);
    }
    let mut out = Set::new();
    let mut next = vec![start];
    while let Some(s) = next.pop() {
        if let Some(children) = links.remove(&s) {
            for id in children {
                if out.insert(id) {
                    next.push(id)
                }
            }
        }
    }
    out
}
pub(super) fn bits(t: &Table, id: Id) -> u8 {
    t.iter()
        .enumerate()
        .fold(0, |m, (n, s)| m | ((s.contains(&id) as u8) << n))
}
fn union(t: &Table, n: usize) -> Set {
    t[..n].iter().flatten().copied().collect()
}
/// Shared interpretation of member pairs on a graph projection or in the
/// full inventory. The caller chooses the authorised set of candidate ids.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(in crate::desk::ui) enum Membership {
    #[default]
    Both,
    Either,
    Left,
    Right,
}
impl Membership {
    pub(in crate::desk::ui) const CHOICES: [(Self, &'static str); 4] = [
        (Self::Both, "共同收录"),
        (Self::Either, "任一收录"),
        (Self::Left, "仅第一组"),
        (Self::Right, "仅第二组"),
    ];
    pub(in crate::desk::ui) fn matches(self, a: bool, b: bool) -> bool {
        match self {
            Self::Both => a && b,
            Self::Either => a || b,
            Self::Left => a && !b,
            Self::Right => b && !a,
        }
    }
    fn step(self, back: bool) -> Self {
        let i = Self::CHOICES
            .iter()
            .position(|(op, _)| *op == self)
            .unwrap_or_default();
        Self::CHOICES[(i + if back { 3 } else { 1 }) % 4].0
    }
}
fn compare(t: &Table, (a, b): (usize, usize), op: Membership, exact: bool) -> Set {
    t[a].union(&t[b])
        .copied()
        .filter(|id| op.matches(t[a].contains(id), t[b].contains(id)))
        .filter(|&id| op != Membership::Both || !exact || bits(t, id) & 7 == (1 << a | 1 << b))
        .collect()
}
impl Lens {
    pub(super) fn bookmark(&self) -> Self {
        Self {
            trial: None,
            options: false,
            ..*self
        }
    }
    pub(super) fn bind(&mut self, env: &Environment, scope: Id) {
        if self.pair.0 == self.pair.1 {
            self.pair = (0, 1)
        }
        let mut choices = env.scopes.iter().map(|s| s.id).collect::<Vec<_>>();
        let mut counts = HashMap::<Id, usize>::new();
        let work = env.items.iter().map(|w| w.id).collect::<Set>();
        for m in &env.members {
            if work.contains(&m.item) {
                *counts.entry(m.scope).or_default() += 1;
            }
        }
        choices.sort_by_key(|id| {
            (
                std::cmp::Reverse(counts.get(id).copied().unwrap_or_default()),
                *id != scope,
            )
        });
        for n in [0, 2, 3] {
            if !self.scopes[n].is_some_and(|s| choices.contains(&s)) {
                self.scopes[n] = choices
                    .iter()
                    .find(|s| !self.scopes.contains(&Some(**s)))
                    .copied();
            }
        }
        if !self.reference_scope.is_some_and(|id| choices.contains(&id)) {
            self.reference_scope = Some(scope);
            self.reference_parent = None;
            self.recursive = false;
        }
        let table = self.table(env);
        if !self.detail
            && self.selected.is_some_and(|id| {
                !union(&table, 4).contains(&id) && !(self.recursive && self.refs(env).contains(&id))
            })
        {
            self.selected = None;
            self.detail = false
        } else if self.grouped
            && let Some(id) = self.selected
        {
            self.expanded = Some(bits(&table, id));
            self.group_focus = None;
        }
    }
    // Browsing the members of a scope must not swap columns or destroy
    // the pair used for an advanced comparison.
    fn choose_reference(&mut self, next: Id) {
        self.reference_scope = Some(next);
        self.reference_parent = None;
        self.recursive = false;
        self.selected = None;
        self.detail = false;
        self.trial = None;
        self.group_focus = None;
    }
    fn choose(&mut self, n: usize, next: Id) {
        self.reference_parent = None;
        self.recursive = false;
        if let Some(i) = self.scopes.iter().position(|s| *s == Some(next)) {
            self.scopes.swap(n, i)
        } else {
            self.scopes[n] = Some(next);
        }
        self.trial = None;
        self.detail = false;
        self.selected = None;
        self.group_focus = None;
        self.expanded = None;
    }
    fn name(&self, n: usize, e: &Environment) -> String {
        if n == 1 {
            format!("当日待办 · {}", e.date.format("%m-%d"))
        } else {
            self.scopes[n].map_or_else(|| "未选择".into(), |id| label(e, id))
        }
    }
    fn table(&self, e: &Environment) -> Table {
        let mut t = std::array::from_fn(|i| {
            if i == 1 {
                e.today.clone()
            } else {
                members(e, self.scopes[i])
            }
        });
        t[1].extend(self.trial);
        t
    }
    fn expandable(&self, env: &Environment) -> bool {
        self.reference_scope.is_some_and(|scope| {
            env.members.iter().any(|m| {
                m.scope == scope && m.item != scope && env.scopes.iter().any(|s| s.id == m.item)
            })
        })
    }
    fn refs(&self, env: &Environment) -> Set {
        if self.recursive
            && let Some(s) = self.reference_scope
        {
            reachable(s, &env.members)
        } else {
            members(env, self.reference_scope)
        }
    }
    // Layout and keyboard traversal share the same path order, including
    // repeated objects reached through different collections.
    fn reference_rows(&self, env: &Environment, width: f32) -> Vec<ReferenceRow> {
        let columns = reference_columns(width);
        let mut paths = vec![(3, self.reference_scope)];
        if self.recursive {
            let scopes: Set = env.scopes.iter().map(|s| s.id).collect();
            paths.extend(
                self.refs(env)
                    .into_iter()
                    .filter(|&id| Some(id) != self.reference_scope && scopes.contains(&id))
                    .map(|id| (2, Some(id))),
            );
        }
        let mut links: BTreeMap<Id, Set> = BTreeMap::new();
        for m in &env.members {
            links.entry(m.scope).or_default().insert(m.item);
        }
        let mut rows = vec![];
        for (n, parent) in paths {
            let ids = parent
                .and_then(|id| links.remove(&id))
                .unwrap_or_default()
                .into_iter()
                .collect::<Vec<_>>();
            rows.push(ReferenceRow::Heading(n, parent, ids.len()));
            rows.extend(
                ids.chunks(columns)
                    .map(|ids| ReferenceRow::Members(parent, ids.to_vec())),
            );
            if n == 3 && self.expandable(env) {
                rows.push(ReferenceRow::Expand);
            }
        }
        rows
    }

    pub(super) fn step_reference(
        &mut self,
        env: &Environment,
        width: f32,
        by: isize,
    ) -> Option<usize> {
        let rows = self.reference_rows(env, width);
        let mut order = vec![];
        for (index, row) in rows.iter().enumerate() {
            if let ReferenceRow::Members(scope, ids) = row {
                order.extend(ids.iter().map(|&id| (index, *scope, id)));
            }
        }
        let index = order
            .iter()
            .position(|(_, scope, id)| {
                Some(*id) == self.selected && *scope == self.reference_parent
            })
            .or_else(|| {
                order
                    .iter()
                    .position(|(_, _, id)| Some(*id) == self.selected)
            })
            .map_or(0, |i| i.saturating_add_signed(by).min(order.len() - 1));
        let &(row, parent, id) = order.get(index)?;
        self.selected = Some(id);
        self.reference_parent = parent;
        self.group_focus = None;
        Some(row)
    }

    fn resolve(&self, env: &Environment, tab: Tab) -> Option<Entry> {
        if self.detail {
            return self
                .selected
                .filter(|&id| object_visible(env, id))
                .map(Entry::Object);
        }
        let rows = self.visible(env, tab);
        match self.current() {
            Some(entry) => rows.contains(&entry).then_some(entry),
            None => rows.first().copied(),
        }
    }

    fn ids(&self, e: &Environment, tab: Tab) -> Vec<Id> {
        let t = self.table(e);
        if tab == Tab::Boundary {
            return boundary::slots(e, &t).into_iter().flatten().collect();
        }
        if tab == Tab::References {
            return self.refs(e).into_iter().collect();
        }
        union(&t, 4).into_iter().collect()
    }
    fn visible(&self, env: &Environment, tab: Tab) -> Vec<Entry> {
        if tab != Tab::Matrix || !self.grouped {
            return self.ids(env, tab).into_iter().map(Entry::Object).collect();
        }
        let mut entries = Vec::new();
        for (mask, ids) in matrix_groups(&self.table(env), true) {
            entries.push(Entry::Group(mask));
            if self.expanded == Some(mask) {
                entries.extend(ids.into_iter().map(Entry::Object));
            }
        }
        entries
    }
    fn current(&self) -> Option<Entry> {
        self.selected
            .map(Entry::Object)
            .or_else(|| self.group_focus.map(Entry::Group))
    }
    fn toggle_group(&mut self, mask: u8) {
        self.expanded = (self.expanded != Some(mask)).then_some(mask);
        self.group_focus = Some(mask);
        self.selected = None;
        self.detail = false;
    }
    pub(super) fn step(&mut self, e: &Environment, tab: Tab, n: isize) -> usize {
        let visible = self.visible(e, tab);
        let index = self
            .current()
            .and_then(|entry| visible.iter().position(|v| *v == entry))
            .map_or(0, |i| i.saturating_add_signed(n).min(visible.len() - 1));
        self.selected = None;
        self.group_focus = None;
        match visible.get(index) {
            Some(Entry::Object(id)) => self.selected = Some(*id),
            Some(Entry::Group(mask)) => {
                self.group_focus = Some(*mask);
                self.detail = false;
            }
            None => self.detail = false,
        }
        index
    }
    fn candidate(&self, env: &Environment) -> Option<Id> {
        let active = |id| {
            !env.today.contains(&id)
                && env
                    .items
                    .iter()
                    .any(|i| i.id == id && !i.inbox && i.status.is_active())
        };
        if let Some(id) = self.trial {
            return Some(id);
        }
        self.selected.filter(|&id| active(id))
    }
}
fn segment(id: impl Into<ElementId>, name: impl Into<String>, active: bool) -> Stateful<Div> {
    control(id)
        .rounded_sm()
        .border_1()
        .border_color(rgb(if active {
            colors().accent
        } else {
            colors().border
        }))
        .text_color(rgb(if active {
            colors().accent
        } else {
            colors().text
        }))
        .bg(rgb(if active { colors().select } else { colors().bg }))
        .child(name.into())
}
pub(super) fn moment(d: &Desk, e: &Environment, id: Id) -> String {
    if let Some(i) = e.items.iter().find(|i| i.id == id) {
        if !i.status.is_active() {
            return inspect::work_status(i.status).into();
        }
        if let Some(b) = i.block {
            let local = b.start.with_timezone(&d.zone);
            let day = if local.date_naive() == e.date {
                "当日".into()
            } else {
                local.format("%m-%d").to_string()
            };
            return format!("{day}  {}", local.format("%H:%M"));
        }
        if let Some(day) = i.due {
            return format!("{} 截止", day.format("%m-%d"));
        }
        return "未排期".into();
    }
    if e.scopes.iter().any(|s| s.id == id) {
        "集合对象".into()
    } else {
        "资源".into()
    }
}
impl Workbench {
    fn set_selector(
        &self,
        e: &Environment,
        n: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        use gpui_kit::component::{
            Sizable as _,
            button::{Button, ButtonVariants as _},
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        let lens = self.room.sets;
        let references = self.room.tab == Tab::References;
        let current = if references {
            lens.reference_scope
        } else {
            lens.scopes[n]
        };
        let name = if references {
            current.map_or_else(|| "请选择集合".into(), |id| label(e, id))
        } else {
            lens.name(n, e)
        };
        let scope = self.shown.scope;
        let options = e
            .scopes
            .iter()
            .map(|s| {
                let id = s.id;
                let count = e.members.iter().filter(|m| m.scope == id).count();
                let suffix =
                    if !references && current != Some(id) && lens.scopes.contains(&Some(id)) {
                        " · 交换位置"
                    } else {
                        ""
                    };
                (id, format!("{} · {count}{suffix}", label(e, id)))
            })
            .collect::<Vec<_>>();
        let view = cx.weak_entity();
        Button::new(("set-selector", n))
            .small()
            .ghost()
            .tab_stop(false)
            .label(name.chars().take(14).collect::<String>())
            .dropdown_caret(true)
            .tooltip("直接选择集合")
            .dropdown_menu(move |mut menu, _, _| {
                if lens.trial.is_some() {
                    menu = menu.item(PopupMenuItem::new("更换集合将退出试排").disabled(true));
                }
                for (id, text) in &options {
                    let id = *id;
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(text.clone())
                            .checked(current == Some(id))
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |app, cx| {
                                    if app.page != Page::Scopes
                                        || app.room.browsing()
                                        || (app.room.tab == Tab::References) != references
                                        || app.sending
                                        || app.form.is_some()
                                        || app.shown.scope != scope
                                        || app.room.sets != lens
                                        || !app.room.visible_env(&app.shown).is_some_and(|env| {
                                            env.scopes.iter().any(|s| s.id == id)
                                        })
                                    {
                                        app.notice =
                                            Some("当前范围或选择已变，请重新选择。".into());
                                    } else if current != Some(id) {
                                        app.remember();
                                        if references {
                                            app.room.sets.choose_reference(id);
                                        } else {
                                            app.room.sets.choose(n, id);
                                        }
                                        app.room.reference_scroll.set_offset(Default::default());
                                        app.room.matrix_scroll.set_offset(Default::default());
                                    }
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            })
    }
    pub(in crate::desk::ui) fn analyse_membership(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (selection, filter) = if self.page == Page::Board {
            (self.shown.focus, self.nav.canvas.collection_filter())
        } else {
            (self.room.document, None)
        };
        // Ownership does not imply that a collection lists this object.
        // Prefer a pinned filter or an actual membership of the selection.
        let scope = filter
            .or_else(|| {
                let id = selection?;
                self.room
                    .visible_env(&self.shown)?
                    .members
                    .iter()
                    .filter(|m| m.item == id)
                    .min_by_key(|m| m.scope != self.shown.scope)
                    .map(|m| m.scope)
            })
            .unwrap_or(self.shown.scope);
        self.open_room_tab(Tab::References, w, cx);
        if self.page != Page::Scopes || self.room.tab != Tab::References {
            return;
        }
        if let Some(env) = self.room.visible_env(&self.shown)
            && env.scopes.iter().any(|s| s.id == scope)
        {
            let selected = selection
                .filter(|&id| env.members.iter().any(|m| m.scope == scope && m.item == id));
            self.room.sets.choose_reference(scope);
            self.room.sets.selected = selected;
            self.room.reference_scroll.set_offset(Default::default());
        }
        cx.notify();
    }

    pub(in crate::desk::ui) fn follow_member_projection(
        &mut self,
        work: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.page != Page::Scopes || self.room.browsing() {
            return false;
        }
        let Some(id) = self.room.sets.selected else {
            return false;
        };
        if self.room.visible_env(&self.shown).is_some_and(|e| {
            if work {
                e.items.iter().any(|item| item.id == id && !item.inbox)
            } else {
                e.resources.iter().any(|r| r.id == id)
            }
        }) {
            self.open_member(id, true, w, cx);
            return true;
        }
        false
    }

    fn open_member(&mut self, id: Id, graph: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending
            || self.room.editing()
            || self.form.is_some()
            || self.room.decision.is_some()
        {
            return;
        }
        let current = self
            .room
            .visible_env(&self.shown)
            .filter(|env| object_visible(env, id));
        let Some(env) = current else {
            self.error = Some("原对象已无法查看，请重新选择。".into());
            cx.notify();
            return;
        };
        if env.items.iter().any(|item| item.id == id) {
            if graph && env.items.iter().any(|item| item.id == id && item.inbox) {
                self.notice = Some("先将收件整理为工作，再查看依赖。".into());
                cx.notify();
                return;
            }
            self.open_item(id, graph, w, cx);
            if graph && self.nav.mode == Mode::Graph && self.page == Page::Board {
                self.nav.canvas.recenter();
                self.show_work_list(false, cx);
            }
        } else if graph && env.resources.iter().any(|r| r.id == id) {
            if self.resource_titles().iter().any(|r| r.0 == id) {
                self.select_map_node(id, w, cx);
            } else {
                self.notice = Some("该资料不在当前引用范围，请从原归属打开。".into());
                cx.notify();
            }
        } else if graph {
            self.open_room_tab(Tab::References, w, cx);
            self.room.sets.choose_reference(id);
            self.room.reference_scroll.set_offset(Default::default());
            cx.notify();
        } else {
            self.remember();
            self.room.home();
            self.read_object(id, w, cx);
        }
    }

    fn open_member_detail(&mut self, id: Id, graph: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.room.sets.detail && self.room.sets.selected == Some(id) {
            self.open_member(id, graph, w, cx);
        } else {
            self.notice = Some("对象选择已变化，请重新核对。".into());
            cx.notify();
        }
    }

    pub(super) fn query_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        if matches!(key, "enter" | "g") {
            match self.room.sets.resolve(env, self.room.tab) {
                Some(Entry::Object(id)) => self.open_member(id, key == "g", w, cx),
                Some(Entry::Group(mask)) => self.room.sets.toggle_group(mask),
                None => self.notice = Some("没有可打开的对象，请重新选择。".into()),
            }
            cx.notify();
            return;
        }
        let Some(env) = &self.room.inventory else {
            return;
        };
        let lens = &mut self.room.sets;
        match key {
            "h" | "l" => {
                lens.op = lens.op.step(key == "h");
                lens.detail = false;
            }
            "space" if self.room.tab == Tab::Matrix && lens.grouped => {
                match lens.resolve(env, self.room.tab) {
                    Some(Entry::Group(mask)) => lens.toggle_group(mask),
                    Some(Entry::Object(id)) => {
                        lens.trial = if lens.trial.is_some() {
                            None
                        } else {
                            lens.candidate(env)
                        };
                        lens.expanded = Some(bits(&lens.table(env), id));
                    }
                    None => {}
                }
            }
            "space" if self.room.tab == Tab::References => {
                if lens.expandable(env) {
                    lens.recursive = !lens.recursive;
                }
            }
            "space" => {
                lens.trial = if lens.trial.is_some() {
                    None
                } else {
                    lens.candidate(env)
                }
            }
            _ => {}
        }
    }
    pub(super) fn trial_control(&self, e: &Environment, cx: &mut Context<Self>) -> Div {
        let lens = &self.room.sets;
        let mut line = row();
        if self.room.tab != Tab::References
            && let Some(id) = lens.candidate(e)
        {
            line = line.child(
                outline("trial")
                    .max_w(px(300.))
                    .child(icon(
                        if lens.trial.is_some() {
                            Icon::Undo
                        } else {
                            Icon::Plus
                        },
                        colors().amber,
                    ))
                    .child(div().truncate().child(if lens.trial.is_some() {
                        "撤销试排".into()
                    } else {
                        format!(
                            "试排至 {} · {}",
                            e.date.format("%m-%d"),
                            crate::reading::plain(&label(e, id))
                        )
                    }))
                    .on_click(cx.listener(|a, _, w, cx| {
                        if a.room.sets.trial.take().is_some() {
                            cx.notify();
                        } else {
                            a.scope_key("space", w, cx);
                        }
                    })),
            );
        }
        if let Some(id) = lens.trial
            && self.room.tab != Tab::References
            && self.shown.can_write_work()
            && self.shown.view.rows.iter().any(|row| row.item.id == id)
        {
            line = line.child(
                outline("schedule-trial")
                    .child("打开排期…")
                    .on_click(cx.listener(move |a, _, w, cx| {
                        if a.room.sets.trial != Some(id)
                            || a.sending
                            || a.form.is_some()
                            || a.offline.is_some()
                            || a.shown.confirm
                            || !a.room.visible_env(&a.shown).is_some_and(|env| {
                                env.items.iter().any(|item| {
                                    item.id == id && !item.inbox && item.status.is_active()
                                })
                            })
                        {
                            return;
                        }
                        a.inspect_visible_work(id, w, cx);
                        if a.page == Page::Board
                            && a.shown.focus == Some(id)
                            && a.enabled(Task::Schedule)
                        {
                            a.room.sets.trial = None;
                            a.schedule_trial(w, cx);
                        }
                    })),
            );
        }
        line
    }
    pub(super) fn pick_member(&mut self, id: Id, cx: &mut Context<Self>) {
        self.room.sets.group_focus = None;
        self.room.sets.reference_parent = None;
        if self.room.tab == Tab::Matrix
            && self.room.sets.grouped
            && let Some(env) = &self.room.inventory
        {
            self.room.sets.expanded = Some(bits(&self.room.sets.table(env), id));
        }
        self.room.sets.detail = true;
        self.room.sets.options = false;
        self.room.sets.selected = Some(id);
        cx.notify();
    }
    fn side(
        &self,
        e: &Environment,
        t: &Table,
        result: &Set,
        legend: Option<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = &self.room.sets;
        let refs = self.room.tab == Tab::References;
        let mut side = column()
            .flex_1()
            .min_h_0()
            .px_4()
            .py_3()
            .bg(rgb(colors().panel))
            .gap_3()
            .id(format!(
                "scope-inspect-{:?}",
                p.selected.filter(|_| p.detail)
            ))
            .overflow_y_scroll()
            .children(legend);
        if p.detail
            && let Some(id) = p.selected
        {
            if !object_visible(e, id) {
                return side.child(caption("原对象已无法查看，请重新选择。"));
            }
            side = side
                .child(mono(format!("#{}", boundary::tag(id))).text_color(rgb(colors().accent)))
                .child(crate::components::title_inline(&label(e, id)))
                .child(caption(moment(&self.shown, e, id)));
            if let Some(i) = e.items.iter().find(|i| i.id == id) {
                side = side.child(pane::fact("项目层级", scope_caption(&self.shown, i.home)));
                let pre = e
                    .relations
                    .iter()
                    .filter(|r| r.source == id && r.kind == RelationKind::Requires);
                for r in pre {
                    let target = r.target;
                    side = side.child(
                        control(format!("pre-{target}"))
                            .child(crate::reading::decorated("前置   ", &label(e, target), ""))
                            .on_click(cx.listener(move |a, _, _, cx| a.pick_member(target, cx))),
                    );
                }
            }
            side = side.child(caption("直接属于"));
            for n in 0..4 {
                if n == 1 && p.trial == Some(id) {
                    side = side.child(
                        caption(format!("B · {} · 试排，尚未保存", e.date))
                            .text_color(rgb(colors().amber)),
                    );
                } else if t[n].contains(&id) {
                    side = side.child(div().text_color(rgb(group_inks()[n])).child(format!(
                        "{}   {}   {}",
                        MARK[n],
                        LETTER[n],
                        p.name(n, e)
                    )))
                }
            }
            let (open, graph) = if let Some(item) = e.items.iter().find(|r| r.id == id) {
                if item.inbox {
                    ("打开收件", None)
                } else {
                    ("打开工作", Some("查看依赖图"))
                }
            } else if e.resources.iter().any(|r| r.id == id) {
                ("打开正文", Some("查看引用图"))
            } else {
                ("进入范围", Some("查看收录关系"))
            };
            let mut actions =
                row()
                    .flex_wrap()
                    .child(primary_button("inspect-selected", open).on_click(
                        cx.listener(move |a, _, w, cx| a.open_member_detail(id, false, w, cx)),
                    ));
            if let Some(graph) = graph {
                actions = actions.child(outline("graph-selected").child(graph).on_click(
                    cx.listener(move |a, _, w, cx| a.open_member_detail(id, true, w, cx)),
                ));
            }
            return side.child(actions);
        }
        let expr = if refs {
            side = side.child(caption("集合成员 · 不改变账号权限"));
            if p.recursive && p.expandable(e) {
                side = side.child(caption("已递归展开下级集合。"));
                "包含下级集合"
            } else {
                "直接收录"
            }
            .to_owned()
        } else {
            let (a, b) = p.pair;
            let (x, y) = (p.name(a, e), p.name(b, e));
            let mut pairs = row().flex_none().flex_wrap().gap_1();
            for (i, j) in [(0, 1), (0, 2), (1, 2), (2, 3), (0, 3), (1, 3)] {
                if j == 3 && self.room.tab != Tab::Matrix {
                    continue;
                }
                pairs = pairs.child(
                    segment(
                        ("pair", i * 4 + j),
                        format!("{} · {}", LETTER[i], LETTER[j]),
                        p.pair == (i, j),
                    )
                    .w(px(74.))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.room.sets.pair = (i, j);
                        app.room.sets.exact = false;
                        cx.notify()
                    })),
                );
            }
            let mut ops = row().flex_none().flex_wrap().gap_1();
            for (i, (op, name)) in Membership::CHOICES.into_iter().enumerate() {
                ops = ops.child(segment(("op", i), name, p.op == op).w(px(118.)).on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.room.sets.op = op;
                        cx.notify();
                    }),
                ));
            }
            side = side
                .child(caption("按直接成员"))
                .child(caption(format!("① {x}　② {y}")))
                .child(pairs)
                .child(caption("运算"))
                .child(ops);
            if b < 3 && p.op == Membership::Both {
                side = side.child(
                    control("exclude")
                        .child(if p.exact { "☑" } else { "□" })
                        .child(format!("排除也属于「{}」的对象", p.name(3 - a - b, e)))
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.room.sets.exact = !a.room.sets.exact;
                            cx.notify()
                        })),
                );
            }
            match p.op {
                Membership::Either => "全部收录",
                Membership::Left => "仅第一组收录",
                Membership::Right => "仅第二组收录",
                Membership::Both if p.exact && b < 3 => "仅两组共同收录",
                Membership::Both => "共同收录",
            }
            .to_owned()
        };
        side = side.child(
            row()
                .flex_none()
                .border_t_1()
                .border_color(rgb(colors().border))
                .pt_3()
                .child(title(expr).text_color(rgb(colors().accent)).flex_1())
                .child(caption(format!("{} 个对象", result.len()))),
        );
        for &id in result {
            side = side.child(
                pane::entry_inline(
                    format!("result-{id}"),
                    Icon::Layers,
                    label(e, id),
                    Some(moment(&self.shown, e, id)),
                    false,
                )
                .on_click(cx.listener(move |a, _, _, cx| a.pick_member(id, cx))),
            );
        }
        if refs {
            side = side.child(caption(if p.expandable(e) {
                "可沿收录逐层展开。遇到已访问的对象停止，保留集合本身。"
            } else {
                "当前集合没有可展开的下级集合。"
            }));
        } else {
            let (a, b) = p.pair;
            let relation = if t[a].is_empty() || t[b].is_empty() {
                "有一组尚未收录任何对象".to_owned()
            } else if t[a] == t[b] {
                "成员相同，身份独立".into()
            } else if t[a].is_subset(&t[b]) {
                "第一组的成员都在第二组中".to_owned()
            } else if t[b].is_subset(&t[a]) {
                "第二组的成员都在第一组中".to_owned()
            } else {
                format!(
                    "共有 {} 项，并集 {} 项",
                    t[a].intersection(&t[b]).count(),
                    t[a].union(&t[b]).count()
                )
            };
            side = side.child(caption(relation));
            if p.trial.is_some() {
                side = side
                    .child(caption("试排仅用于对照，未写入日程。").text_color(rgb(colors().amber)))
            }
        }
        side
    }
    fn matrix(&self, e: &Environment, t: &Table, result: &Set, cx: &mut Context<Self>) -> Div {
        let p = &self.room.sets;
        let mut list = pane::scroll("matrix").track_scroll(&self.room.matrix_scroll);
        let groups = matrix_groups(t, p.grouped);
        for (mask, ids) in groups {
            if p.grouped {
                let active = p.expanded == Some(mask);
                list = list.child(
                    segment(
                        ("mask", mask as usize),
                        format!(
                            "{}   {}     {} 个对象",
                            if active { "−" } else { "+" },
                            (0..4)
                                .filter(|n| mask & (1 << n) != 0)
                                .map(|n| MARK[n])
                                .collect::<String>(),
                            ids.len()
                        ),
                        p.group_focus == Some(mask) || active,
                    )
                    .on_click(cx.listener(move |a, _, _, cx| {
                        a.room.sets.toggle_group(mask);
                        cx.notify()
                    })),
                );
                if !active {
                    continue;
                }
            }
            for id in ids {
                let mut line = row()
                    .flex_none()
                    .id(format!("member-{id}"))
                    .h(px(46.))
                    .border_b_1()
                    .border_color(rgb(colors().border))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .child(
                        div()
                            .truncate()
                            .flex_1()
                            .child(crate::reading::inline(&label(e, id))),
                    );
                if p.trial == Some(id) {
                    line = line
                        .child(caption("试排").text_color(rgb(colors().amber)))
                        .border_1()
                        .border_dashed()
                        .border_color(rgb(colors().amber));
                }
                if result.contains(&id) {
                    line = line.bg(rgb(colors().select))
                }
                if p.selected == Some(id) {
                    line = line
                        .border_l_2()
                        .border_color(rgb(colors().accent))
                        .pl_2()
                        .bg(rgb(colors().hover));
                }
                for n in 0..4 {
                    line = line.child(
                        row()
                            .justify_center()
                            .w(gpui_kit::relative(0.105))
                            .child(if t[n].contains(&id) { MARK[n] } else { "·" })
                            .text_color(rgb(if t[n].contains(&id) {
                                group_inks()[n]
                            } else {
                                colors().muted
                            })),
                    );
                }
                list = list
                    .child(line.on_click(cx.listener(move |a, _, _, cx| a.pick_member(id, cx))));
            }
        }
        column()
            .flex_1()
            .child(
                row()
                    .flex_none()
                    .py_2()
                    .child(
                        segment(
                            "group",
                            if p.grouped {
                                "逐项查看"
                            } else {
                                "归并同类"
                            },
                            p.grouped,
                        )
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.room.sets.grouped = !a.room.sets.grouped;
                            a.room.sets.selected = None;
                            a.room.sets.group_focus = None;
                            a.room.sets.detail = false;
                            a.room.sets.expanded = None;
                            a.room.matrix_scroll.set_offset(Default::default());
                            cx.notify()
                        })),
                    )
                    .child(div().flex_1())
                    .children((0..4).map(|n| {
                        row()
                            .w(gpui_kit::relative(0.105))
                            .justify_center()
                            .child(LETTER[n])
                            .text_color(rgb(group_inks()[n]))
                    })),
            )
            .child(list)
    }
    fn references(&self, e: &Environment, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = &self.room.sets;
        let mut pane = pane::scroll("references")
            .track_scroll(&self.room.reference_scroll)
            .gap_2()
            .py_3();
        let mut counts = BTreeMap::<Id, usize>::new();
        for member in &e.members {
            *counts.entry(member.scope).or_default() += 1;
        }
        let scopes: Set = e.scopes.iter().map(|s| s.id).collect();
        let mut highlighted = false;
        for section in p.reference_rows(e, width) {
            match section {
                ReferenceRow::Heading(n, scope, count) => {
                    pane = pane.child(
                        row()
                            .flex_none()
                            .h(px(32.))
                            .gap_2()
                            .child(div().text_color(rgb(group_inks()[n])).child(MARK[n]))
                            .child(
                                title(scope.map_or_else(|| "未选择".into(), |s| label(e, s)))
                                    .text_size(px(15.)),
                            )
                            .child(caption(format!("{count:02}")))
                            .child(div().flex_1().h(px(1.)).bg(rgb(colors().border))),
                    );
                    if count == 0 {
                        pane = pane.child(
                            caption(if n == 3 {
                                "当前集合没有直接成员"
                            } else {
                                "该子集合没有直接成员"
                            })
                            .ml_4()
                            .mb_2(),
                        );
                    }
                }
                ReferenceRow::Members(scope, ids) => {
                    let mut cards = row().w_full().flex_none().gap_2();
                    let blanks = reference_columns(width).saturating_sub(ids.len());
                    for id in ids {
                        let nested = scopes.contains(&id);
                        let focused = !highlighted
                            && p.selected == Some(id)
                            && (p.reference_parent.is_none() || p.reference_parent == scope);
                        highlighted |= focused;
                        let mut card = column()
                            .flex_1()
                            .min_w_0()
                            .h(px(84.))
                            .justify_center()
                            .px_3()
                            .gap_1()
                            .rounded(px(7.))
                            .bg(rgb(if focused {
                                colors().selected_tint
                            } else if nested {
                                colors().purple_fill
                            } else {
                                colors().panel
                            }))
                            .border_1()
                            .border_color(rgb(if focused {
                                colors().focus
                            } else {
                                colors().border
                            }))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(colors().hover)))
                            .child(caption(if nested {
                                "↳  集合引用"
                            } else {
                                "直接成员"
                            }))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_height(px(19.))
                                    .line_clamp(if nested { 1 } else { 2 })
                                    .text_ellipsis()
                                    .overflow_hidden()
                                    .child(crate::reading::inline(&label(e, id))),
                            );
                        if nested {
                            card = card.child(caption(format!(
                                "{} 个直接成员",
                                counts.get(&id).copied().unwrap_or(0)
                            )));
                        }
                        cards = cards.child(card.id(format!("ref-{scope:?}-{id}")).on_click(
                            cx.listener(move |a, _, _, cx| {
                                a.pick_member(id, cx);
                                a.room.sets.reference_parent = scope;
                            }),
                        ));
                    }
                    pane = pane.child(cards.children((0..blanks).map(|_| div().flex_1())));
                }
                ReferenceRow::Expand => {
                    pane = pane.child(
                        row().justify_center().flex_none().child(
                            outline("expand-reference")
                                .child(if p.recursive {
                                    "↑  收起引用"
                                } else {
                                    "↓  展开引用"
                                })
                                .on_click(cx.listener(|a, _, w, cx| a.scope_key("space", w, cx))),
                        ),
                    );
                }
            }
        }
        pane
    }
    pub(super) fn query_page(
        &self,
        e: &Environment,
        tabs: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = &self.room.sets;
        let t = p.table(e);
        let tab = self.room.tab;
        let result = if tab == Tab::References {
            p.refs(e)
        } else {
            compare(&t, p.pair, p.op, p.exact && p.pair.1 < 3)
        };
        let mut legend = row().flex_wrap().flex_none().py_2();
        for n in 0..4 {
            if tab == Tab::Boundary && n == 3 || tab == Tab::References && n != 3 {
                continue;
            }
            let mut pill =
                row()
                    .flex_none()
                    .gap_1()
                    .child(div().text_color(rgb(group_inks()[n])).child(
                        if tab == Tab::References {
                            MARK[n].to_string()
                        } else {
                            format!("{} {}", MARK[n], LETTER[n])
                        },
                    ));
            pill = if n == 1 {
                pill.child(caption(p.name(n, e)))
            } else {
                pill.child(self.set_selector(e, n, cx))
            };
            let count = if tab == Tab::References {
                result.len()
            } else {
                t[n].len()
            };
            legend =
                legend.child(pill.child(mono(count.to_string()).text_color(rgb(colors().muted))));
        }
        legend = legend
            .child(div().flex_1())
            .child(self.trial_control(e, cx))
            .child(
                control("reset-sets")
                    .child(icon(Icon::Undo, colors().muted))
                    .child("复位")
                    .on_click(cx.listener(|a, _, w, cx| a.scope_key("r", w, cx))),
            );
        let small = width < SPLIT_WIDTH;
        let center = canvas_width(width, self.room.sets_folded);
        let mut panel = None;
        if (small && (p.options || p.detail)) || center < width {
            let header = if p.detail {
                pane::header("对象详情").child(control("return-query").child("返回").on_click(
                    cx.listener(|a, _, _, cx| {
                        a.room.sets.detail = false;
                        cx.notify()
                    }),
                ))
            } else if tab == Tab::References {
                pane::header("收录关系")
            } else {
                pane::header("比较集合")
            };
            let frame = pane::frame(Role::Inspect, if small { width } else { DETAIL_WIDTH });
            if small {
                return frame
                    .flex_1()
                    .border_l_0()
                    .child(header)
                    .child(self.side(e, &t, &result, (!p.detail).then_some(legend), cx))
                    .child(self.scope_footer(cx));
            }
            panel = Some(
                frame
                    .child(header)
                    .child(self.side(e, &t, &result, None, cx))
                    .child(self.scope_footer(cx)),
            );
        }
        let mut body = column().flex_1().px_4();
        if !small || height > 410. {
            body = body.child(legend);
        }

        if tab == Tab::References {
            body = body.child(self.references(e, center, cx))
        } else if tab == Tab::Matrix {
            body = body.child(self.matrix(e, &t, &result, cx))
        } else {
            body = body.child(self.boundary(e, &t, &result, height, cx))
        }
        let mut footer = pane::footer().flex_wrap();
        if p.trial.is_some() {
            let mut before = t.clone();
            before[1] = e.today.clone();
            let count = compare(&before, p.pair, p.op, p.exact && p.pair.1 < 3).len();
            footer = footer.child(
                caption(format!(
                    "试排 · {} {} · 结果 {count} → {} 项 · 未写入日程",
                    e.date,
                    self.shown.zone,
                    result.len()
                ))
                .text_color(rgb(colors().amber)),
            );
        } else {
            footer = footer.child(caption(format!("{} 个结果", result.len())));
        }
        if tab == Tab::References {
            let works = self
                .shown
                .view
                .rows
                .iter()
                .filter(|r| !r.item.inbox && result.contains(&r.item.id))
                .count();
            footer = footer.child(caption(format!("当前工作范围内 {works} 项工作")));
        } else if t[2].is_empty() {
            footer = footer.child(caption(format!("{} 暂无成员", p.name(2, e))));
        }
        if center > 750. && height > 410. && p.trial.is_none() {
            footer = footer
                .child(div().flex_1())
                .child(caption(if tab == Tab::References {
                    if p.expandable(e) {
                        "Tab / ↑ ↓  选择      Enter  打开      Space  展开引用"
                    } else if result.is_empty() {
                        "点击集合名称切换"
                    } else {
                        "Tab / ↑ ↓  选择      Enter  打开"
                    }
                } else {
                    "1 / 2 / 3  切换视图      J K  选择      H L  运算      Space  试排"
                }))
        }
        if panel.is_none() {
            footer = footer
                .child(div().flex_1())
                .child(self.details_toggle(false, cx));
        }
        let main = column().flex_1().child(tabs).child(body).child(footer);
        row()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .items_stretch()
            .gap_0()
            .child(main)
            .children(panel)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn member_lookup_opens_current_scope_and_leaves_comparison_in_place() {
        let [scope, other, rev] = [1, 2, 3].map(Id::from_u128);
        let env = super::super::test_environment(scope, other, rev);
        let mut lens = Lens::default();
        lens.bind(&env, scope);
        assert_eq!(lens.reference_scope, Some(scope));
        let columns = lens.scopes;
        lens.choose_reference(other);
        assert_eq!(lens.scopes, columns);
        assert_eq!(lens.reference_scope, Some(other));
        assert!(lens.selected.is_none());
    }
    #[test]
    fn reference_controls_are_visible_only_for_nested_collections() {
        use mcbtodo_client::model::workspace::Member;
        let [scope, doc, rev, child] = [1, 2, 3, 4].map(Id::from_u128);
        let mut env = super::super::test_environment(scope, doc, rev);
        let lens = Lens {
            reference_scope: Some(scope),
            ..Lens::default()
        };
        assert!(matches!(
            lens.reference_rows(&env, 740.).as_slice(),
            [ReferenceRow::Heading(3, _, 0)]
        ));
        env.members.push(Member { scope, item: doc });
        assert!(!lens.expandable(&env));
        let mut nested = env.scopes[0].clone();
        nested.id = child;
        env.scopes.push(nested);
        env.members.push(Member { scope, item: child });
        assert!(lens.expandable(&env));
        assert!(matches!(
            lens.reference_rows(&env, 740.).last(),
            Some(ReferenceRow::Expand)
        ));
    }
    #[test]
    fn opening_an_external_dependency_resolves_its_own_id_or_stops() {
        use mcbtodo_client::model::workspace::Member;
        let [scope, external, rev, first] = [1, 2, 3, 4].map(Id::from_u128);
        let mut env = super::super::test_environment(scope, external, rev);
        env.members.push(Member { scope, item: first });
        let mut lens = Lens {
            selected: Some(external),
            detail: true,
            reference_scope: Some(scope),
            ..Lens::default()
        };
        assert_eq!(
            lens.resolve(&env, Tab::References),
            Some(Entry::Object(external))
        );
        lens.detail = false;
        assert_eq!(lens.resolve(&env, Tab::References), None);
        lens.detail = true;
        env.resources.clear();
        assert_eq!(lens.resolve(&env, Tab::References), None);
    }

    #[test]
    fn reference_traversal_distinguishes_repeated_objects_by_visible_path() {
        use mcbtodo_client::model::workspace::Member;
        let [scope, item, rev, inner] = [1, 2, 3, 4].map(Id::from_u128);
        let mut env = super::super::test_environment(scope, item, rev);
        let mut second = env.scopes[0].clone();
        second.id = inner;
        env.scopes.push(second);
        env.members.extend([
            Member { scope, item },
            Member { scope, item: inner },
            Member { scope: inner, item },
        ]);
        let mut lens = Lens {
            recursive: true,
            reference_scope: Some(scope),
            ..Lens::default()
        };
        assert_eq!(lens.step_reference(&env, 480., 1), Some(1));
        assert_eq!(
            (lens.reference_parent, lens.selected),
            (Some(scope), Some(item))
        );
        assert_eq!(lens.step_reference(&env, 480., 1), Some(1));
        assert_eq!(lens.step_reference(&env, 480., 1), Some(4));
        assert_eq!(
            (lens.reference_parent, lens.selected),
            (Some(inner), Some(item))
        );
        assert_eq!(lens.step_reference(&env, 480., -1), Some(1));
        assert_eq!(lens.selected, Some(inner));
    }

    #[test]
    fn folded_details_give_the_fourth_member_room_on_the_first_row() {
        use mcbtodo_client::model::workspace::Member;
        let [scope, doc, rev] = [1, 2, 3].map(Id::from_u128);
        let mut env = super::super::test_environment(scope, doc, rev);
        env.members = (4..8)
            .map(|id| Member {
                scope,
                item: Id::from_u128(id),
            })
            .collect();
        for (width, folded, row) in [(990., false, 2), (990., true, 1), (850., false, 1)] {
            let mut lens = Lens {
                reference_scope: Some(scope),
                selected: Some(Id::from_u128(6)),
                ..Lens::default()
            };
            assert_eq!(
                lens.step_reference(&env, canvas_width(width, folded), 1),
                Some(row)
            );
            assert_eq!(lens.selected, Some(Id::from_u128(7)));
        }
    }

    #[test]
    fn reference_cycle_keeps_the_scope_and_stops_at_repeated_members() {
        use mcbtodo_client::model::workspace::Member;
        let [a, b, x] = [1, 2, 3].map(Id::from_u128);
        let edge = |scope, item| Member { scope, item };
        assert_eq!(
            reachable(a, &[edge(a, b), edge(b, x), edge(b, a), edge(a, x)]),
            Set::from([a, b, x])
        );
        assert_eq!(reachable(a, &[edge(a, b), edge(b, x)]), Set::from([b, x]));
    }
    #[test]
    fn trial_excludes_inbox_finished_and_already_scheduled_without_falling_back_to_another_selection()
     {
        use mcbtodo_client::model::{
            WorkItemStatus,
            workspace::{Member, WorkItem},
        };
        let [scope, id, rev, active, inbox, completed, today] =
            [1, 2, 3, 4, 5, 6, 7].map(Id::from_u128);
        let mut env = super::super::test_environment(scope, id, rev);
        for item in [active, inbox, completed, today] {
            env.items.push(WorkItem {
                id: item,
                home: scope,
                rev: 1,
                title: "工作".into(),
                due: None,
                block: None,
                extra_blocks: vec![],
                execution: Default::default(),
                inbox: item == inbox,
                status: if item == completed {
                    WorkItemStatus::Completed
                } else {
                    WorkItemStatus::Todo
                },
            });
            env.members.push(Member { scope, item });
        }
        env.today.insert(today);
        let mut lens = Lens::default();
        lens.bind(&env, scope);
        assert_eq!(lens.candidate(&env), None);
        for item in [id, inbox, completed, today] {
            lens.selected = Some(item);
            assert_eq!(lens.candidate(&env), None);
        }
        lens.selected = Some(active);
        lens.trial = lens.candidate(&env);
        assert!(lens.table(&env)[1].contains(&active));
        assert!(!env.today.contains(&active));
        lens.selected = Some(today);
        assert_eq!(lens.candidate(&env), Some(active));
    }
    #[test]
    fn design_example_keeps_trial_and_explicit_members_separate() {
        let set = |items: &[u128]| items.iter().copied().map(Id::from_u128).collect::<Set>();
        let mut t = [
            set(&[41, 42, 43, 47, 54, 65]),
            set(&[41, 42, 43, 44, 45, 46]),
            set(&[42, 43, 54]),
            Set::new(),
        ];
        assert_eq!(union(&t, 3).len(), 9);
        assert_eq!(compare(&t, (0, 1), Membership::Both, false).len(), 3);
        assert!(!t[2].is_subset(&t[1]));
        t[1].insert(Id::from_u128(54));
        assert_eq!(compare(&t, (0, 1), Membership::Both, false).len(), 4);
        assert_eq!(compare(&t, (0, 1), Membership::Both, true), set(&[41]));
        assert!(t[2].is_subset(&t[1]));
    }
}
