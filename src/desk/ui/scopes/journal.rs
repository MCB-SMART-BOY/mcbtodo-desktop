//! A period is a reading lens, never another copy of the work or the calendar.
use super::*;
use chrono::{NaiveDate, Utc};
mod entry;
pub(super) use entry::Entry;
mod view;
use directory::label;
use mcbtodo_client::model::{
    WorkItemStatus,
    workspace::{Activity, RecentKind, WorkItem},
};

const PAGES: [Sheet; 3] = [Sheet::Note, Sheet::Plan, Sheet::Review];
const SCALES: [Scale; 4] = [Scale::Day, Scale::Week, Scale::Month, Scale::Year];

#[derive(PartialEq, Eq, Clone)]
struct Address {
    scope: Id,
    cursor: Cursor,
    period: Period,
    ticket: u64,
}
struct Leaf {
    page: Sheet,
    revision: Option<Id>,
    text: Result<String, String>,
}
struct Reading {
    markdown: BTreeMap<Id, prose::Outline>,
    pages: Vec<Leaf>,
    activity: Result<Activity, String>,
    related: Vec<(Period, Sheet, Id)>,
    entries: Vec<(Entry, Result<String, String>)>,
    resources: Vec<Id>,
    scheduled: Vec<Id>,
    planned_count: usize,
}
pub(super) struct Book {
    scale: Scale,
    anchor: Option<NaiveDate>,
    page: Sheet,
    address: Option<Address>,
    reading: Option<Reading>,
    expanded: bool,
    show_all_work: bool,
    children: Option<bool>,
    pub(super) scroll: ScrollHandle,
    reveal: Option<Sheet>,
    restore_y: Option<gpui_kit::Point<gpui_kit::Pixels>>,
}
impl Book {
    pub(super) fn has_links(&self) -> bool {
        self.reading
            .as_ref()
            .is_some_and(|r| r.markdown.values().any(|m| !m.links.is_empty()))
    }
    pub(super) fn markdown(&self, id: Id) -> Option<&prose::Outline> {
        self.reading.as_ref()?.markdown.get(&id)
    }
}
impl Default for Book {
    fn default() -> Self {
        Self {
            scale: Scale::Day,
            anchor: None,
            page: Sheet::Note,
            address: None,
            reading: None,
            expanded: false,
            show_all_work: false,
            children: None,
            scroll: ScrollHandle::new(),
            reveal: None,
            restore_y: None,
        }
    }
}
impl Book {
    pub(super) fn prepare_scroll(&mut self) {
        if self.reading.is_none() {
            return;
        }
        if let Some(scroll) = self.restore_y.take() {
            self.scroll.set_offset(scroll);
        }
        if let Some(page) = self.reveal.take() {
            // The first four children are always heading, entries, plan and review.
            self.scroll.scroll_to_item(match page {
                Sheet::Note => 1,
                Sheet::Plan => 2,
                Sheet::Review => 3,
            });
        }
    }
    pub(super) fn position(&self) -> (Scale, Option<NaiveDate>, Sheet) {
        (self.scale, self.anchor, self.page)
    }
    pub(super) fn restore(
        &mut self,
        pos: (Scale, Option<NaiveDate>, Sheet),
        scroll: gpui_kit::Point<gpui_kit::Pixels>,
    ) {
        (self.scale, self.anchor, self.page) = pos;
        self.restore_y = Some(scroll);
        self.reveal = None;
    }
    pub(super) fn can_edit_inline(&self, edit: &Editor, today: NaiveDate) -> bool {
        match edit.op {
            Operation::Write(period, page) => {
                self.period(today) == Some(period) && self.leaf(page).is_some()
            }
            Operation::Entry(entry) => {
                self.period(today) == Some(entry.period) && self.reading.is_some()
            }
            _ => false,
        }
    }
    pub(super) fn page(&self) -> Sheet {
        self.page
    }
    fn period(&self, today: NaiveDate) -> Option<Period> {
        Period::new(self.scale, self.anchor.unwrap_or(today)).ok()
    }
    fn turn(&mut self, period: Period, page: Sheet) {
        self.anchor = Some(period.start);
        self.scale = period.scale;
        self.page = page;
        self.reveal = (page != Sheet::Note).then_some(page);
    }
    fn leaf(&self, page: Sheet) -> Option<&Leaf> {
        self.reading.as_ref()?.pages.iter().find(|l| l.page == page)
    }
}

pub(super) fn daily_entry_id(env: &Environment, scope: Id) -> Option<Id> {
    Entry::new(scope, Period::new(Scale::Day, env.date).ok()?, env).map(|e| e.id)
}

pub(super) fn entry_dates(env: &Environment, scope: Id) -> BTreeMap<Id, NaiveDate> {
    Entry::visible(env, scope)
        .into_iter()
        .map(|e| (e.id, e.period.start))
        .collect()
}

pub(super) fn work_title(markdown: &str) -> String {
    let mut prose = None;
    let mut heading = None;
    let mut pending = None;
    let mut fence: Option<(char, usize)> = None;
    for line in markdown.lines().map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            let marker = line.chars().next().unwrap();
            let after = line.trim_start_matches(marker);
            let width = line.len() - after.len();
            if let Some((start, n)) = fence {
                if marker == start && width >= n && after.trim().is_empty() {
                    fence = None;
                }
            } else {
                fence = Some((marker, width));
            }
            continue;
        }
        if fence.is_some() || line.is_empty() || line.starts_with("![") {
            continue;
        }
        if line.starts_with('#') {
            let text = line.trim_start_matches('#').trim();
            if !text.is_empty() {
                heading.get_or_insert(text);
            }
            continue;
        }
        let text = ["- ", "* ", "+ "]
            .iter()
            .find_map(|s| line.strip_prefix(s))
            .unwrap_or(line)
            .trim_start();
        if let Some(item) = text.strip_prefix("[ ]") {
            if !item.trim().is_empty() {
                pending = Some(item.trim());
                break;
            }
        } else if !text.starts_with("[x]") && !text.starts_with("[X]") && !text.is_empty() {
            prose.get_or_insert(text);
        }
    }
    [pending, prose, heading]
        .into_iter()
        .flatten()
        .find_map(|line| {
            // Use the same inline grammar as the reader. Never put pasted
            // image bytes or the hidden URL of a labelled link in a task title.
            let visible = if line.len() <= 4096 {
                prose::parse(line)?.to_string()
            } else if !line.contains("](") {
                line.chars().take(120).collect()
            } else {
                return None;
            };
            let title = visible.trim();
            (!title.is_empty()).then(|| title.chars().take(120).collect())
        })
        .unwrap_or_default()
}

#[test]
fn extract_pending_before_date_or_done() {
    assert_eq!(work_title("# 周二\n- [x] 交片\n- [ ] 核对通知"), "核对通知");
    assert_eq!(work_title("```md\n- [ ] 示例\n```\n* [ ] 复核"), "复核");
    assert_eq!(work_title("自选段落"), "自选段落");
    assert!(work_title("- [X] 已做").is_empty());
}

#[test]
fn imported_notes_offer_readable_work_titles_without_image_or_link_data() {
    assert_eq!(work_title("# 首映前准备\n\n**排期建议**"), "排期建议");
    assert_eq!(
        work_title("# 剧场\n\n- [ ] 核对 [门票](https://example.org/name)"),
        "核对 门票"
    );
    assert_eq!(
        work_title("# 现场\n\n![图片](data:image/png;base64,AAAA)"),
        "现场"
    );
    assert_eq!(
        work_title("# 现场\n\n~~~~text\n~~~\n- [ ] 不是任务\n~~~~"),
        "现场"
    );
}

impl Room {
    fn current_document_text(&self, desk: &Desk, id: Id, revision: Id) -> Option<&str> {
        let (item, rev, body) = self.opened.as_ref()?;
        if self.document != Some(id) || (*item, *rev) != (id, revision) {
            return None;
        }
        self.visible_env(desk)?
            .resources
            .iter()
            .any(|doc| doc.id == id && doc.revision == revision)
            .then_some(body)
    }

    pub(in crate::desk) fn journal_day(&self, date: NaiveDate) -> Option<NaiveDate> {
        if self.is_journal() && self.document.is_none() && self.journal.scale == Scale::Day {
            Some(self.journal.anchor.unwrap_or(date))
        } else {
            None
        }
    }
}

#[test]
fn denied_reads_drop_cached_documents_even_when_reauthorization_has_the_same_cursor() {
    let desk = crate::desk::tests::desk();
    let (id, revision) = (Id::from_u128(21), Id::from_u128(22));
    let mut env = super::test_environment(desk.scope, id, revision);
    env.editable = false;
    env.date = desk.view.date;
    env.cursor = desk.view.cursor.clone();
    let mut room = Room {
        observed_scope: Some(desk.scope),
        load: 8,
        ..Default::default()
    };
    room.inventory = Some(env.clone());
    room.select_document(id, true);
    room.opened = Some((id, revision, "原文".to_owned()));
    room.loading = Some((id, revision));
    assert_eq!(
        room.current_document_text(&desk, id, revision),
        Some("原文")
    );
    room.inventory.as_mut().unwrap().resources[0].revision = Id::new_v4();
    assert_eq!(room.current_document_text(&desk, id, revision), None);
    room.invalidate_access();
    assert!(room.visible_env(&desk).is_none());
    assert!(room.document.is_none() && room.opened.is_none() && room.loading.is_none());
    room.observed_scope = Some(desk.scope);
    room.inventory = Some(env);
    assert!(!room.accepts_load(8, desk.scope, true));
    assert_eq!(room.current_document_text(&desk, id, revision), None);
    assert!(room.is_journal());
}

impl Workbench {
    pub(in crate::desk) fn follow_today(&mut self) {
        self.room.journal.anchor = None;
    }

    fn journal_board(&mut self, period: Period, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.room.editing() {
            return;
        }
        if period.scale != Scale::Day || self.form.is_some() {
            // Don't guess a date for a longer period or retarget a saved form.
            self.navigate(Page::Board, w, cx);
        } else if period.start == self.shown.view.date {
            self.set_mode(Mode::Week, w, cx);
        } else {
            self.submit(
                Source::Switch(Page::Board, DeskAction::Day(Some(period.start))),
                w,
                cx,
            );
        }
    }

    pub(super) fn load_journal(&mut self, cx: &mut Context<Self>) {
        if self.room.tab != Tab::Journal || self.room.document.is_some() || self.room.editing() {
            return;
        }
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        let Some(period) = self.room.journal.period(env.date) else {
            return;
        };
        let scope = self.shown.scope;
        let ticket = self.room.load;
        let key = Address {
            scope,
            cursor: env.cursor.clone(),
            period,
            ticket,
        };
        if self.room.journal.address.as_ref() == Some(&key) {
            return;
        }
        let desk = self.shown.clone();
        let mut scheduled = period
            .items(env, scope, desk.zone)
            .iter()
            .map(|i| i.id)
            .collect::<Vec<_>>();
        let planned_count = scheduled.len();
        let entries = Entry::visible(env, scope);
        let mut pages = BTreeSet::from(PAGES.map(|p| period.id(scope, p)));
        pages.extend(entries.iter().filter(|e| e.period == period).map(|e| e.id));
        // A newly extracted work item is relevant before it has a time block.
        for link in env
            .relations
            .iter()
            .filter(|l| l.kind == RelationKind::Describes && pages.contains(&l.target))
        {
            if !scheduled.contains(&link.source)
                && env.items.iter().any(|i| {
                    i.id == link.source
                        && !i.inbox
                        && (i.status.is_active() || i.status == WorkItemStatus::Completed)
                })
            {
                scheduled.push(link.source);
            }
        }
        let mut related: Vec<_> = period
            .related(env, scope)
            .into_iter()
            .map(|(when, sheet, _)| (when, sheet, when.id(scope, sheet)))
            .collect();
        if period.scale != Scale::Day {
            // At most one headline per day. The full set opens on that day.
            let mut dated = BTreeSet::new();
            for entry in &entries {
                if period.contains(entry.period.start) && dated.insert(entry.period.start) {
                    related.push((entry.period, Sheet::Note, entry.id));
                }
            }
            related.sort_by_key(|(when, _, _)| {
                (std::cmp::Reverse(when.start), when.scale != Scale::Day)
            });
        }
        let sheet_ids = related
            .iter()
            .map(|(_, _, id)| *id)
            .chain(pages)
            .chain(entries.iter().map(|e| e.id))
            .collect::<BTreeSet<_>>();
        let mut resources = env
            .resources
            .iter()
            .filter(|doc| doc.home == scope && !sheet_ids.contains(&doc.id))
            .map(|doc| doc.id)
            .collect::<Vec<_>>();
        let related = view::rollup(&related);
        let docs = PAGES.map(|page| (page, period.revision(env, scope, page)));
        let book = &mut self.room.journal;
        if book.address.as_ref().is_none_or(|old| old.scope != scope) {
            book.children = None;
        }
        if book
            .address
            .as_ref()
            .is_none_or(|old| old.period != period || old.scope != scope)
        {
            book.expanded = false;
            book.show_all_work = false;
            book.scroll = ScrollHandle::new();
        }
        book.address = Some(key.clone());
        book.reading = None;
        cx.spawn(async move |this, cx| {
            let reading = cx
                .background_spawn(async move {
                    let mut markdown = BTreeMap::new();
                    let pages = docs
                        .into_iter()
                        .map(|(page, rev)| {
                            let revision = rev.as_ref().ok().copied().flatten();
                            let text = rev
                                .and_then(|rev| match rev {
                                    None => Ok(String::new()),
                                    Some(rev) => desk.read_resource(period.id(scope, page), rev),
                                })
                                .map_err(|e| crate::workspace_client::message(&e));
                            if let Ok(body) = &text {
                                markdown
                                    .insert(period.id(scope, page), prose::outline_of(body, true));
                            }
                            Leaf {
                                page,
                                revision,
                                text,
                            }
                        })
                        .collect();
                    let entries = entries
                        .into_iter()
                        .filter(|e| e.period == period)
                        .filter_map(|entry| {
                            let text = desk
                                .read_resource(entry.id, entry.revision?)
                                .map_err(|e| crate::workspace_client::message(&e));
                            if let Ok(body) = &text {
                                markdown.insert(entry.id, prose::outline_of(body, true));
                            }
                            Some((entry, text))
                        })
                        .collect();
                    let activity = desk
                        .activity(period)
                        .map_err(|e| crate::workspace_client::message(&e));
                    if let Ok(activity) = &activity {
                        resources.sort_by_key(|id| {
                            activity
                                .recent
                                .iter()
                                .position(|e| e.id == *id)
                                .unwrap_or(usize::MAX)
                        });
                    }
                    Reading {
                        markdown,
                        entries,
                        resources,
                        pages,
                        activity,
                        scheduled,
                        planned_count,
                        related,
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.read_denied || app.room.load != ticket {
                    return;
                }
                let book = &mut app.room.journal;
                if book.address.as_ref() == Some(&key) {
                    book.reading = Some(reading);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn entry_text(&self, entry: Entry) -> Option<&str> {
        let env = self.room.visible_env(&self.shown)?;
        let book = &self.room.journal;
        let key = book.address.as_ref()?;
        if key.ticket != self.room.load
            || key.cursor != env.cursor
            || key.period != entry.period
            || key.scope != self.shown.scope
            || book.period(env.date) != Some(entry.period)
        {
            return None;
        }
        if entry.revision.is_none() {
            return (!env.resources.iter().any(|r| r.id == entry.id)).then_some("");
        }
        book.reading
            .as_ref()?
            .entries
            .iter()
            .find(|(item, _)| *item == entry)?
            .1
            .as_deref()
            .ok()
    }

    fn edit_entry(&mut self, entry: Entry, w: &mut Window, cx: &mut Context<Self>) {
        if self.room.editing() || self.form.is_some() || self.sending || !self.room.is_journal() {
            return;
        }
        if self.entry_text(entry).is_none() {
            self.error = Some("记录已变化，请重新打开核对。".into());
            cx.notify();
            return;
        }
        self.edit_object(Operation::Entry(entry), w, cx);
        if self.room.editing() {
            self.room.journal.page = Sheet::Note;
            self.room.journal.reveal = Some(Sheet::Note);
        }
    }

    pub(super) fn edit_journal_page(
        &mut self,
        page: Sheet,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(period) = self.room.journal.period(self.shown.view.date) else {
            return;
        };
        if page != Sheet::Note || period.scale != Scale::Day {
            self.edit_sheet(page, w, cx);
            return;
        }
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        if let Some(entry) = Entry::new(self.shown.scope, period, env) {
            self.edit_entry(entry, w, cx);
        } else {
            self.error = Some("无法新建记录，请核对日期与工作区。".into());
            cx.notify();
        }
    }

    pub(super) fn sheet_text(&self, period: Period, page: Sheet) -> Option<&str> {
        let env = self.room.visible_env(&self.shown)?;
        let book = &self.room.journal;
        let key = book.address.as_ref()?;
        if key.ticket != self.room.load
            || key.cursor != env.cursor
            || key.period != period
            || key.scope != self.shown.scope
            || book.period(env.date) != Some(period)
        {
            return None;
        }
        book.leaf(page)?.text.as_deref().ok()
    }

    pub(in crate::desk::ui) fn source_text(&self, id: Id, revision: Id) -> Option<&str> {
        if self.room.document == Some(id) {
            // A view refresh can invalidate this body before its replacement
            // has arrived. Even a queued click must use the current revision.
            return self.room.current_document_text(&self.shown, id, revision);
        }
        let book = &self.room.journal;
        if let Some((entry, _)) = book
            .reading
            .as_ref()?
            .entries
            .iter()
            .find(|(e, _)| e.id == id && e.revision == Some(revision))
        {
            return self.entry_text(*entry);
        }
        let period = book.address.as_ref()?.period;
        let page = PAGES
            .into_iter()
            .find(|page| period.id(self.shown.scope, *page) == id)?;
        if book.leaf(page)?.revision == Some(revision) {
            self.sheet_text(period, page)
        } else {
            None
        }
    }

    pub(super) fn edit_sheet(&mut self, page: Sheet, w: &mut Window, cx: &mut Context<Self>) {
        if self.room.editing() || self.form.is_some() || self.sending {
            return;
        }
        self.room.select(Tab::Journal);
        self.room.journal.page = page;
        self.load_journal(cx);
        if let Some(period) = self.room.journal.period(self.shown.view.date) {
            if self.room.journal.reading.is_none() {
                self.error = Some("正在读取原文，请稍后再试。".into());
            } else {
                self.edit_object(Operation::Write(period, page), w, cx);
                self.room.journal.reveal = Some(page);
            }
        }
        cx.notify();
    }
    pub(super) fn journal_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(key, "b" | "d" | "4" | "5" | "6" | "7" | "[" | "]" | "t") {
            self.remember();
        }
        if self.room.document.is_some()
            && matches!(
                key,
                "4" | "5" | "6" | "7" | "[" | "]" | "t" | "i" | "p" | "r"
            )
        {
            self.room.select(Tab::Journal);
            self.load_journal(cx);
        }
        let book = &mut self.room.journal;
        match key {
            "b" => self.room.select(Tab::Journal),
            "d" => self.room.select(Tab::Directory),
            _ if self.room.tab != Tab::Journal => return false,
            "i" => self.edit_journal_page(Sheet::Note, w, cx),
            "e" => {
                if let Some(entry) = book
                    .reading
                    .as_ref()
                    .and_then(|r| r.entries.first().map(|(entry, _)| *entry))
                {
                    self.edit_entry(entry, w, cx);
                } else if book.leaf(Sheet::Note).is_some_and(|l| l.revision.is_some()) {
                    self.edit_sheet(Sheet::Note, w, cx);
                }
            }
            "p" => self.edit_sheet(Sheet::Plan, w, cx),
            "r" => self.edit_sheet(Sheet::Review, w, cx),
            "o" | "w" => {
                let source = if book.page == Sheet::Note
                    && let Some((entry, _)) = book.reading.as_ref().and_then(|r| r.entries.first())
                {
                    entry.revision.map(|rev| (entry.id, rev))
                } else {
                    book.address.as_ref().and_then(|k| {
                        let rev = book.leaf(book.page)?.revision?;
                        Some((k.period.id(k.scope, book.page), rev))
                    })
                };
                if let Some((id, rev)) = source {
                    if key == "o" {
                        self.open_resource(id, w, cx);
                    } else {
                        self.edit_object(Operation::Extract(id, rev), w, cx);
                    }
                }
            }
            "4" | "5" | "6" | "7" => book.scale = SCALES[(key.as_bytes()[0] - b'4') as usize],
            "t" => self.submit(Source::Button(DeskAction::Day(None)), w, cx),
            "[" | "]" => {
                if let Some(period) = book
                    .period(self.shown.view.date)
                    .and_then(|p| p.step(if key == "[" { -1 } else { 1 }))
                {
                    book.turn(period, Sheet::Note);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}

impl Workbench {
    pub(super) fn period_info(&self, env: &Environment, cx: &mut Context<Self>) -> Div {
        let Some(reading) = &self.room.journal.reading else {
            return column().child(caption("正在读取本期工作…"));
        };
        let planned = &reading.scheduled[..reading.planned_count];
        let items = env
            .items
            .iter()
            .map(|i| (i.id, i))
            .collect::<BTreeMap<_, _>>();
        let completed = planned
            .iter()
            .filter(|id| {
                items
                    .get(id)
                    .is_some_and(|i| i.status == WorkItemStatus::Completed)
            })
            .count();
        let mut info = column()
            .flex_none()
            .gap_1()
            .text_size(px(12.))
            .child(pane::fact(
                "本期安排",
                format!("已完成 {completed} / {}", planned.len()),
            ))
            .child(caption("按截止日或时段相交，含本范围和直接收录的工作。").text_size(px(11.)));
        let all = self.room.journal.show_all_work;
        let hidden = planned.len().saturating_sub(12)
            + (reading.scheduled.len() - planned.len()).saturating_sub(6);
        for (index, id) in reading.scheduled.iter().copied().enumerate() {
            if !all && (index < planned.len() && index >= 12 || index >= planned.len() + 6) {
                continue;
            }
            if index == reading.planned_count {
                info = info.child(pane::group("仅关联本期记录").px_0());
            }
            if let Some(item) = items.get(&id) {
                info = info.child(
                    pane::entry_inline(
                        ("period-work", index),
                        Icon::List,
                        item.title.clone(),
                        None,
                        false,
                    )
                    .on_click(cx.listener(move |a, _, w, cx| {
                        if a.shown.view.rows.iter().any(|r| r.item.id == id) {
                            a.inspect_journal_work(id, w, cx);
                        } else {
                            a.open_item(id, false, w, cx);
                        }
                    })),
                );
            }
        }
        if hidden > 0 {
            info = info.child(
                control("period-work-toggle")
                    .child(if all {
                        "收起列表".into()
                    } else {
                        format!("另有 {hidden} 项，展开全部")
                    })
                    .on_click(cx.listener(|a, _, _, cx| {
                        a.room.journal.show_all_work = !a.room.journal.show_all_work;
                        cx.notify();
                    })),
            );
        }
        info = info
            .child(pane::rule())
            .child(pane::group("本期发生").px_0());
        match &reading.activity {
            Ok(activity) => {
                info = info
                    .child(caption(format!(
                        "完成 {} 次 · 重开 {} 次",
                        activity.completed, activity.reopened
                    )))
                    .child(
                        caption(format!("按发生时归属 · {}", self.shown.zone)).text_size(px(11.)),
                    );
                if activity.omitted > 0 {
                    info = info.child(caption(format!(
                        "明细仅最近 {} 次，已省略 {} 次。",
                        activity.events.len(),
                        activity.omitted
                    )));
                }
                if env.editable {
                    info = info
                        .child(pane::rule())
                        .child(pane::group("最近编辑").px_0())
                        .child(
                            caption("独立于本期 · 最近 32 批、1 MiB 内最多 8 个对象。")
                                .text_size(px(11.)),
                        );
                    for record in &activity.recent {
                        let id = record.id;
                        info = info.child(
                            pane::entry_inline(
                                format!("recent-{id}"),
                                Icon::History,
                                label(env, id),
                                None,
                                false,
                            )
                            .on_click(cx.listener(move |a, _, w, cx| a.read_object(id, w, cx))),
                        );
                    }
                }
            }
            Err(message) => {
                info = info.child(caption(message.clone()).text_color(rgb(colors().amber)))
            }
        }
        info
    }
}
