//! Keep bookmarks and link targets in unfolded source slots. Only the
//! virtual list uses compact row numbers while a section is closed.
use super::*;

#[derive(Default)]
pub(super) struct Sections {
    pub(super) ends: BTreeMap<usize, usize>,
    pub(super) closed: BTreeSet<usize>,
    rows: Vec<usize>,
    pub(super) count: usize,
}

impl Sections {
    pub(super) fn new(index: &Outline, skip: usize) -> Self {
        let count = index.blocks.len() + index.plain.len() + 2 - skip;
        let mut ends = BTreeMap::new();
        let mut stack = Vec::new();
        // Only top-level heading blocks delimit sections. A heading inside
        // a quote or a list stays inside its containing Markdown block.
        for (n, block) in index.blocks.iter().skip(skip).enumerate() {
            if !block.heading {
                continue;
            }
            let Some(&(level, _)) = index.headings.get(&block.line) else {
                continue;
            };
            let slot = n + 1;
            while stack.last().is_some_and(|&(_, depth)| depth >= level) {
                let (start, _) = stack.pop().unwrap();
                if slot > start + 1 {
                    ends.insert(start, slot);
                }
            }
            stack.push((slot, level));
        }
        for (start, _) in stack {
            if count - 1 > start + 1 {
                ends.insert(start, count - 1);
            }
        }
        Self {
            ends,
            count,
            ..Default::default()
        }
    }

    pub(super) fn rebuild(&mut self) {
        self.rows.clear();
        if self.closed.is_empty() {
            return;
        }
        let mut i = 0;
        while i < self.count {
            self.rows.push(i);
            i = if self.closed.contains(&i) {
                self.ends[&i]
            } else {
                i + 1
            };
        }
    }

    pub(super) fn source(&self, row: usize) -> Option<usize> {
        if self.rows.is_empty() {
            (row < self.count).then_some(row)
        } else {
            self.rows.get(row).copied()
        }
    }
    pub(super) fn visible(&self, slot: usize) -> Option<usize> {
        if self.rows.is_empty() {
            (slot < self.count).then_some(slot)
        } else {
            self.rows.binary_search(&slot).ok()
        }
    }
    fn reveal(&mut self, slot: usize) -> bool {
        let before = self.closed.len();
        self.closed
            .retain(|&start| !(start < slot && slot < self.ends[&start]));
        if self.closed.len() == before {
            return false;
        }
        self.rebuild();
        true
    }
}

pub(super) struct Find {
    pub(super) doc: (Id, Id),
    field: Entity<InputState>,
    hits: Vec<Hit>,
    current: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Hit {
    line: usize,
    column: usize,
    byte: usize,
}

// Source lines and character columns distinguish repeated hits even when
// several of them belong to one indivisible rendered table or paragraph.
fn matches_in(text: &str, query: &str) -> Vec<Hit> {
    let query = query.trim();
    let mut hits = Vec::new();
    if query.is_empty() {
        return hits;
    }
    for (line, raw) in text.lines().enumerate() {
        let mut previous = 0;
        let mut column = 0;
        for (at, _) in raw.match_indices(query) {
            column += raw[previous..at].chars().count();
            previous = at;
            // Derive the UTF-8 offset from the slice, including CRLF boundaries.
            let byte = raw.as_ptr() as usize - text.as_ptr() as usize + at;
            hits.push(Hit { line, column, byte });
        }
    }
    hits
}

fn step_hit(current: usize, total: usize, back: bool) -> Option<usize> {
    if total == 0 {
        return None;
    }
    Some(if back {
        (current + total - 1) % total
    } else {
        (current + 1) % total
    })
}

impl Library {
    fn show_hit(&mut self, hit: Option<Hit>) {
        self.link_ticket = self.link_ticket.wrapping_add(1);
        self.spotlight = None;
        if let Some(hit) = hit {
            self.go_to_line(hit.line);
            if let Some(place) = &mut self.place {
                place.hit_byte = Some(hit.byte);
                self.spotlight = place.target;
            }
        } else if let Some(place) = &mut self.place {
            place.hit_byte = None;
        }
    }

    pub(in crate::desk::ui::scopes) fn find_composing(&self, cx: &App) -> bool {
        self.find
            .as_ref()
            .is_some_and(|f| f.field.read(cx).is_composing())
    }
    pub(super) fn source_offset(&self, mut at: ListOffset) -> ListOffset {
        at.item_ix = self.sections.source(at.item_ix).unwrap_or_default();
        at
    }
    pub(super) fn reset_list(&mut self) {
        let count = if self.sections.rows.is_empty() {
            self.sections.count
        } else {
            self.sections.rows.len()
        };
        self.reader = Some(ListState::new(count, ListAlignment::Top, px(300.)));
    }
    pub(super) fn scroll_source(&mut self, mut at: ListOffset) {
        if self.sections.visible(at.item_ix).is_none() && self.sections.reveal(at.item_ix) {
            self.reset_list();
        }
        at.item_ix = self.sections.visible(at.item_ix).unwrap_or_default();
        if let Some(list) = &self.reader {
            list.scroll_to(at);
        }
    }
    fn fold(&mut self, slot: Option<usize>, close: bool) {
        let Some(mut top) = self.position().map(|p| p.offset) else {
            return;
        };
        let s = &mut self.sections;
        match slot {
            Some(k) if s.ends.contains_key(&k) => {
                if close {
                    s.closed.insert(k);
                } else {
                    s.closed.remove(&k);
                }
            }
            Some(_) => return,
            None if close => s.closed.extend(s.ends.keys().copied()),
            None => s.closed.clear(),
        }
        s.rebuild();
        if s.visible(top.item_ix).is_none() {
            top.item_ix = s
                .rows
                .iter()
                .rev()
                .find(|&&k| k < top.item_ix)
                .copied()
                .unwrap_or(0);
            top.offset_in_item = px(0.);
        }
        self.spotlight = None;
        if let Some(p) = &mut self.place {
            p.target = None;
            p.hit_byte = None;
        }
        self.reset_list();
        self.scroll_source(top);
    }
}

impl Workbench {
    // Caller has already activated the authorized scope. Never resolve a
    // line from a search result against another revision of the document.
    pub(in crate::desk) fn open_resource_at_line(
        &mut self,
        id: Id,
        revision: Id,
        line: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending
            || self.room.composing(cx)
            || self.form.is_some()
            || self.room.decision.is_some()
            || self.nav.shift.is_some()
        {
            return;
        }
        if self.read_denied
            || self.offline.is_some()
            || self.shown.confirm
            || !self.room.visible_env(&self.shown).is_some_and(|env| {
                env.resources
                    .iter()
                    .any(|d| d.id == id && d.revision == revision)
            })
        {
            self.error = Some("文档已变化或不可见，请重新查找。".into());
            cx.notify();
            return;
        }
        if self.room.is_resource_map()
            && self.room.document == Some(id)
            && self.page == Page::Scopes
            && !self.room.editing()
        {
            self.remember();
            self.room.library.close_map();
            self.room.library.shelf.fix(id);
        } else {
            self.open_resource(id, w, cx);
        }
        if self.page != Page::Scopes || self.room.document != Some(id) || self.room.editing() {
            return;
        }
        self.room.library.find = None;
        self.room.library.inspector.overlay = false;
        if self.source_text(id, revision).is_some() {
            self.locate_passage(line, cx);
        } else {
            self.room.library.pending_line = Some((id, revision, line));
        }
    }

    fn can_read_section(&self, id: Id, rev: Id) -> bool {
        !self.read_denied
            && !self.room.editing()
            && !self.room.is_resource_map()
            && self.room.document == Some(id)
            && self.source_text(id, rev).is_some()
    }

    pub(super) fn section_button(
        &self,
        id: Id,
        rev: Id,
        slot: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let closed = self.room.library.sections.closed.contains(&slot);
        control(("fold-heading", slot))
            .px_1()
            .aria_expanded(!closed)
            .aria_label(if closed {
                "展开本节"
            } else {
                "折叠本节"
            })
            .child(icon(
                if closed { Icon::Right } else { Icon::Down },
                colors().muted,
            ))
            .on_click(cx.listener(move |a, _, _, cx| {
                if a.can_read_section(id, rev) {
                    a.room.library.fold(Some(slot), !closed);
                    cx.notify();
                }
            }))
    }

    pub(in crate::desk::ui) fn in_document_find(&self, w: &Window, cx: &App) -> bool {
        use gpui_kit::Focusable as _;
        self.room
            .library
            .find
            .as_ref()
            .is_some_and(|f| f.field.focus_handle(cx).is_focused(w))
    }

    pub(in crate::desk::ui) fn find_open_document(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(id), Some(place)) = (self.room.document, self.room.library.place) else {
            return false;
        };
        if !self.room.is_journal()
            || self.room.composing(cx)
            || self.room.decision.is_some()
            || self.room.picker.is_some()
            || !self.can_read_section(id, place.revision)
        {
            return false;
        }
        self.start_find(id, place.revision, w, cx);
        true
    }

    pub(super) fn start_find(&mut self, id: Id, rev: Id, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_read_section(id, rev) {
            return;
        }
        if let Some(find) = &self.room.library.find {
            find.field.update(cx, |s, cx| s.focus(w, cx));
            return;
        }
        let field = cx.new(|cx| InputState::new(w, cx).placeholder("查找本文"));
        cx.subscribe(&field, |app, field, event: &InputEvent, cx| {
            let Some(f) = &app.room.library.find else {
                return;
            };
            if field != f.field || field.read(cx).is_composing() {
                return;
            }
            match event {
                InputEvent::Change => app.find_in_document(None, cx),
                InputEvent::PressEnter { shift, .. } => app.find_in_document(Some(*shift), cx),
                _ => {}
            }
        })
        .detach();
        self.room.library.find = Some(Find {
            doc: (id, rev),
            field: field.clone(),
            hits: vec![],
            current: 0,
        });
        field.update(cx, |s, cx| s.focus(w, cx));
        cx.notify();
    }

    fn find_in_document(&mut self, previous: Option<bool>, cx: &mut Context<Self>) {
        let Some(find) = &self.room.library.find else {
            return;
        };
        let (id, rev) = find.doc;
        if !self.can_read_section(id, rev) || find.field.read(cx).is_composing() {
            return;
        }
        let lib = &mut self.room.library;
        let Some(find) = &mut lib.find else { return };
        if let Some(back) = previous {
            let Some(next) = step_hit(find.current, find.hits.len(), back) else {
                return;
            };
            find.current = next;
        } else {
            let Some((_, _, text)) = &self.room.opened else {
                return;
            };
            find.hits = matches_in(text, &find.field.read(cx).value());
            find.current = 0;
        }
        let hit = find.hits.get(find.current).copied();
        lib.show_hit(hit);
        cx.notify();
    }

    pub(super) fn reading_tools(&self, id: Id, rev: Id, width: f32, cx: &mut Context<Self>) -> Div {
        let lib = &self.room.library;
        let mut bar = row()
            .px_2()
            .gap_1()
            .flex_none()
            .min_w_0()
            .text_size(px(12.));
        if let Some(f) = &lib.find {
            let label = if let Some(hit) = f.hits.get(f.current) {
                let pos = if width >= 430. {
                    format!(" · {} 行 {} 列", hit.line + 1, hit.column + 1)
                } else {
                    String::new()
                };
                format!("{}/{}{pos}", f.current + 1, f.hits.len())
            } else if f.field.read(cx).value().trim().is_empty() {
                String::new()
            } else {
                "无结果".to_owned()
            };
            bar = bar
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .capture_key_down(cx.listener(|a, e: &gpui_kit::KeyDownEvent, w, cx| {
                            if e.keystroke.key == "escape" && !a.room.composing(cx) {
                                cx.stop_propagation();
                                a.room.library.find = None;
                                a.room.library.spotlight = None;
                                w.focus(&a.focus, cx);
                                cx.notify();
                            }
                        }))
                        .child(Input::new(&f.field).aria_label("查找本文").w_full()),
                )
                .child(caption(label).ml_1().flex_none());
            for (back, name, kind) in [(true, "上一处", Icon::Left), (false, "下一处", Icon::Right)]
            {
                bar = bar.child(
                    control(name)
                        .aria_label(name)
                        .px_1()
                        .child(icon(kind, colors().muted))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            if a.can_read_section(id, rev) {
                                a.find_in_document(Some(back), cx);
                            }
                        })),
                );
            }
            return bar.child(
                control("close-document-find")
                    .aria_label("关闭查找")
                    .px_1()
                    .child(icon(Icon::Close, colors().muted))
                    .on_click(cx.listener(|a, _, w, cx| {
                        if !a.room.composing(cx) {
                            a.room.library.find = None;
                            a.room.library.spotlight = None;
                            w.focus(&a.focus, cx);
                            cx.notify();
                        }
                    })),
            );
        }
        bar = bar.justify_end().flex_wrap();
        if !lib.sections.ends.is_empty() {
            for (close, label) in [(true, "全部折叠"), (false, "全部展开")] {
                bar = bar.child(control(label).px_1().child(label).on_click(cx.listener(
                    move |a, _, _, cx| {
                        if a.can_read_section(id, rev) {
                            a.room.library.fold(None, close);
                            cx.notify();
                        }
                    },
                )));
            }
        }
        bar.child(
            control("find-document")
                .px_1()
                .gap_1()
                .child(icon(Icon::Find, colors().muted))
                .child("查找")
                .on_click(cx.listener(move |a, _, w, cx| a.start_find(id, rev, w, cx))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use prose::samples::{GUIDE, INDEX, LOG, TYPST};

    fn library(text: &str) -> Library {
        let mut lib = Library::default();
        lib.loaded(Id::from_u128(1), Id::from_u128(2), text, true);
        lib
    }

    #[test]
    fn same_titles_fold_independently_and_search_reveals_only_the_matching_branch() {
        let text = GUIDE;
        let mut lib = library(text);
        assert_eq!(
            lib.sections.ends.keys().copied().collect::<Vec<_>>(),
            [2, 4, 6, 8]
        );
        lib.fold(Some(4), true);
        assert_eq!(lib.sections.visible(5), None);
        assert!(lib.sections.visible(7).is_some());
        lib.fold(Some(6), true);
        lib.fold(Some(2), true);
        assert!(lib.sections.visible(9).is_some());
        assert_eq!(lib.sections.visible(6), None);
        let line = matches_in(text, "雾笛回声")[0].line;
        lib.go_to_line(line);
        assert_eq!(lib.sections.closed, BTreeSet::from([4]));
        assert_eq!(lib.position().unwrap().offset.item_ix, 7);
        assert_eq!(lib.reading_byte(), text.find("第二个同名标题"));
        let place = lib.position();
        lib.fold(None, true);
        assert_eq!(lib.sections.rows, [0, 1, 2, 8, 10]);
        lib.restore_place(place);
        assert!(lib.position() == place);
        assert!(lib.sections.closed.contains(&8));
        lib.go_to_line(lib.current_index.resolve("附录").unwrap());
        assert!(lib.sections.visible(9).is_some());
        lib.fold(None, false);
        assert_eq!(lib.sections.visible(5), Some(5));
        assert_eq!(lib.position().unwrap().revision, Id::from_u128(2));
    }

    #[test]
    fn repeated_utf8_hits_and_fenced_headings_preserve_atomic_blocks() {
        let text = "# 当班记录\r\n\r\n## 读数\r\n\r\n海蓝刻度🌊海蓝刻度\r\n\r\n|取样|数量|\r\n|---|---|\r\n|浅水|$2^3$|\r\n\r\n## 注记\r\n\r\n```text\r\n## 看似标题\r\n费用 $9 和 $18\r\n```\r\n\r\n坏式 $\\frac{1}{$，晚潮未退";
        let mut lib = library(text);
        assert_eq!(lib.sections.ends.len(), 2);
        assert_eq!(
            matches_in(text, "海蓝刻度")
                .iter()
                .map(|h| (h.line, h.column))
                .collect::<Vec<_>>(),
            [(4, 0), (4, 5)]
        );
        for (needle, start) in [
            ("浅水", "|取样"),
            ("看似标题", "```text"),
            ("晚潮未退", "坏式"),
        ] {
            lib.fold(None, true);
            lib.go_to_line(matches_in(text, needle)[0].line);
            assert_eq!(lib.reading_byte(), text.find(start));
        }
        assert!(matches_in(text, "   ").is_empty());
        assert!(matches_in(text, "未出现").is_empty());
    }

    #[test]
    fn long_document_pending_jump_is_bound_to_document_and_revision() {
        let mut text = String::from("# 批次记录\n");
        for i in 1..=140 {
            text.push_str(&format!(
                "\n## 第 {i:03} 级\n\n小船编号 {i:03}，重复读数 $x_{i}={i}$。\n"
            ));
        }
        text.push_str("\n末段专属词「白鸥落帆」。\n");
        let hit = matches_in(&text, "白鸥落帆")[0];
        let line = hit.line;
        assert_eq!(line, 562);
        let [id, rev, next] = [1, 2, 3].map(Id::from_u128);
        let mut lib = Library {
            pending_line: Some((id, rev, line)),
            ..Default::default()
        };
        lib.loaded(id, rev, &text, true);
        assert_eq!(lib.reading_byte(), text.find("末段专属词"));
        lib.fold(None, true);
        lib.go_to_line(line);
        assert_eq!(lib.sections.closed.len(), 139);
        assert_eq!(lib.reading_byte(), text.find("末段专属词"));
        lib.show_hit(Some(hit));
        assert_eq!(lib.reading_byte(), text.find("白鸥落帆"));
        assert_eq!(
            lib.sections
                .source(lib.reader.as_ref().unwrap().logical_scroll_top().item_ix),
            lib.spotlight
        );
        lib.pending_line = Some((id, rev, line));
        lib.loaded(id, next, "新修订", true);
        assert!(lib.pending_line.is_none() && lib.spotlight.is_none());
        assert_eq!(lib.position().unwrap().offset.item_ix, 0);
        lib.pending_line = Some((id, next, 1));
        lib.reconcile(&super::super::super::test_environment(id, id, rev), id);
        assert!(lib.pending_line.is_none());
        lib.loaded(id, rev, "# literal\n\n## unchanged", false);
        assert!(lib.sections.ends.is_empty());
        lib.go_to_line(2);
        assert_eq!(lib.position().unwrap().offset.item_ix, 3);
    }

    #[test]
    fn literal_queries_and_reopened_positions_are_local_to_one_document() {
        use prose::samples::{OUTPOST, REPAIRS, SEALED};
        let mut lib = Library::default();
        for (n, (text, count, word)) in [
            (GUIDE, 1, "雾笛回声"),
            (LOG, 2, "晚潮未退"),
            (INDEX, 1, "蓝鲸换气"),
            (REPAIRS, 0, "相同词根"),
            (OUTPOST, 1, "界外孤帆"),
            (SEALED, 1, "封存铆钉"),
        ]
        .into_iter()
        .enumerate()
        {
            let id = Id::from_u128(100 + n as u128);
            let rev = Id::from_u128(200 + n as u128);
            lib.loaded(id, rev, text, true);
            assert_eq!(matches_in(text, "海蓝刻度").len(), count);
            let headings = lib.current_index.headings.clone();
            lib.fold(None, true);
            let hits = matches_in(text, word);
            assert_eq!(hits.len(), 1);
            lib.show_hit(Some(hits[0]));
            let bookmark = lib.position();
            assert_eq!(lib.reading_byte(), text.find(word));
            lib.leave(Some(id));
            assert!(lib.spotlight.is_none() && lib.sections.closed.is_empty());
            lib.restore_place(bookmark);
            lib.loaded(id, rev, text, true);
            assert_eq!(lib.reading_byte(), text.find(word));
            lib.show_hit(None);
            lib.fold(None, false);
            assert_eq!(lib.current_index.headings, headings);
            assert_eq!(lib.position().unwrap().revision, rev);
            lib.leave(Some(id));
        }
    }

    #[test]
    fn occurrence_navigation_survives_crlf_replacement_and_undo_without_reusing_old_offsets() {
        let word = "海蓝刻度";

        let original = LOG.replace('\n', "\r\n").replace("中文", "🌊中文");
        let edited = original.replacen(word, "🌙", 1);
        let mut lib = Library::default();
        for (seq, text, count) in [(1, &original, 2), (2, &edited, 1), (3, &original, 2)] {
            let rev = Id::from_u128(seq);
            lib.loaded(Id::from_u128(88), rev, text, true);
            assert!(lib.spotlight.is_none());
            let hits = matches_in(text, word);
            assert_eq!(hits.len(), count);
            let mut n = 0;
            for back in [true, false, false, true] {
                n = step_hit(n, hits.len(), back).unwrap();
                let hit = hits[n];
                lib.show_hit(Some(hit));
                assert_eq!(
                    lib.reading_byte(),
                    Some(if n == 0 {
                        text.find(word).unwrap()
                    } else {
                        text.rfind(word).unwrap()
                    })
                );
                assert_eq!(&text[hit.byte..hit.byte + word.len()], word);
                assert_eq!(
                    text.lines()
                        .nth(hit.line)
                        .unwrap()
                        .chars()
                        .skip(hit.column)
                        .take(4)
                        .collect::<String>(),
                    word
                );
            }
            let stale = lib.position();
            lib.show_hit(None);
            assert_eq!(lib.position().unwrap().revision, rev);
            assert!(lib.spotlight.is_none() && lib.position().unwrap().hit_byte.is_none());
            lib.restore_place(stale);
            lib.loaded(Id::from_u128(88), Id::from_u128(100 + seq), "短文", true);
            assert_eq!(lib.reading_byte(), Some(0));
            assert!(lib.position().unwrap().hit_byte.is_none());
        }
        assert_eq!(step_hit(0, 0, true), None);
        assert_eq!(matches_in(INDEX, word)[0].column, 1);
    }

    #[test]
    fn plain_typst_navigation_preserves_original_source_without_markdown_projection() {
        let [scope, id, rev] = [1, 2, 3].map(Id::from_u128);
        let mut env = super::super::super::test_environment(scope, id, rev);
        for media in ["text/typst", "text/x-typst", "application/typst"] {
            env.resources[0].media = media.into();
            let entry = visible_entries(&env, scope).find(|d| d.id == id).unwrap();
            assert!(!entry.markdown);
            let mut lib = Library::default();
            lib.loaded(id, rev, TYPST, entry.markdown);
            assert!(lib.current_index.blocks.is_empty() && lib.current_index.headings.is_empty());
            assert_eq!(
                lib.current_index
                    .plain
                    .iter()
                    .map(|r| &TYPST[r.clone()])
                    .collect::<Vec<_>>(),
                TYPST.lines().collect::<Vec<_>>()
            );
            lib.fold(None, true);
            lib.go_to_line(2);
            assert_eq!(lib.reading_byte(), TYPST.find("$ sum_"));
            lib.show_hit(matches_in(TYPST, "桅顶星光").first().copied());
            assert_eq!(lib.reading_byte(), TYPST.find("桅顶星光"));
            assert_eq!(env.resources[0].media, media);
        }
    }

    #[test]
    fn a_heading_inside_a_leading_quote_never_replaces_the_whole_block() {
        let source = "> # 引用中的标题\n> 引用正文\n\n## 另一节\n\n正文";
        let mut lib = library(source);
        assert_eq!(lib.skip_title(), 0);
        lib.fold(None, true);
        lib.go_to_line(1);
        assert_eq!(lib.position().unwrap().offset.item_ix, 1);
        assert_eq!(lib.reading_byte(), Some(0));
    }
}
