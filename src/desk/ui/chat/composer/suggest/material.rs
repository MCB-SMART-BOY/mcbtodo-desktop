//! Incremental @ context. Never retain the document or a material listing.
use super::{Rope, input};
use gpui_kit::component::input::RopeExt;
use std::cell::Cell;

#[derive(Clone, Copy)]
struct Anchor {
    at: usize,
    len: usize,
    layout: usize,
    version: u64,
    context: Option<Context>,
    checkpoint: Checkpoint,
}

// State at the start of the line immediately before the mention. A
// changed closing fence can be replayed without revisiting older lines.
#[derive(Default, Clone, Copy)]
struct Checkpoint {
    offset: usize,
    open: Option<(char, usize)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Context {
    Eligible,
    Fenced,
    Other,
}

#[derive(Default)]
pub(super) struct Cache(Cell<Option<Anchor>>);

#[derive(Debug, PartialEq)]
pub(super) enum Probe {
    Query(String),
    // Neither a mention nor an automatic writing suggestion is possible.
    Suppressed,
    Fallback,
}

impl Cache {
    pub fn clear(&self) {
        self.0.set(None);
    }

    // InputEditsEvent precedes Change. Only a verified single edit strictly
    // after the sigil can inherit its context. Extra layout invalidations,
    // silent replacements, queued edits and full IME replacements go cold.
    pub fn advance(
        &self,
        version: u64,
        layout: usize,
        len: usize,
        start: usize,
        old_end: usize,
        new_end: usize,
    ) {
        let Some(mut a) = self.0.take() else { return };
        if a.version == version
            && layout == a.layout.wrapping_add(1)
            && start <= old_end
            && start <= new_end
            && old_end <= a.len
            && new_end <= len
            && a.len - old_end == len - new_end
        {
            if start <= a.at {
                if a.checkpoint.offset == 0 || start < a.checkpoint.offset {
                    return;
                }
                a.context = None;
            }
            a.len = len;
            a.layout = layout;
            a.version = version.wrapping_add(1);
            self.0.set(Some(a));
        }
    }

    pub fn probe(&self, text: &Rope, caret: usize, version: u64, layout: usize) -> Probe {
        if let Some(s) = text.as_str() {
            return match input::parse(s, caret) {
                Some(token) if token.trigger == input::Trigger::Mention('@') => {
                    Probe::Query(token.query.to_owned())
                }
                _ => Probe::Fallback,
            };
        }
        let Some((b'@', at)) = input::nearby(text, caret) else {
            return Probe::Fallback;
        };
        if !text.is_char_boundary(caret) {
            return Probe::Fallback;
        }
        let len = text.len();
        let saved = self
            .0
            .get()
            .filter(|a| (a.len, a.version, a.layout) == (len, version, layout));
        let context = if let Some(a) = saved
            && a.at == at
            && let Some(kind) = a.context
        {
            kind
        } else {
            let (kind, checkpoint) =
                context(text, at, saved.map(|a| a.checkpoint).unwrap_or_default());
            self.0.set(Some(Anchor {
                at,
                len,
                version,
                layout,
                context: Some(kind),
                checkpoint,
            }));
            kind
        };
        // Always read the live query and suffix, even on a cache hit.
        if context == Context::Other {
            return Probe::Fallback;
        }
        if caret < len && input::bad_right(text.char(caret)) {
            return Probe::Suppressed;
        }
        let query = text.slice(at + 1..caret).to_string();
        if context == Context::Fenced
            && len >= input::HISTORY_LIMIT
            && !query.ends_with(['[', '(', '*', '~', '=', '$'])
        {
            return Probe::Suppressed;
        }
        if context != Context::Eligible || input::invalid_query(&query) {
            return Probe::Fallback;
        }
        Probe::Query(query)
    }
}

fn context(text: &Rope, at: usize, old: Checkpoint) -> (Context, Checkpoint) {
    if text.chunks().find_map(|s| s.trim_start().chars().next()) == Some('/') {
        return (Context::Other, Checkpoint::default());
    }
    let point = text.offset_to_point(at);
    let start = at - point.column;
    let offset = if point.row > 1 {
        text.line_start_offset(point.row - 1)
    } else {
        0
    };
    let previous = if old.offset <= offset {
        old
    } else {
        Checkpoint::default()
    };
    let checkpoint = Checkpoint {
        offset,
        open: fences(text, previous, offset),
    };
    if fences(text, checkpoint, start).is_some() {
        return (Context::Fenced, checkpoint);
    }
    let left = text.slice(start..at);
    if left.chars().next() == Some('\t')
        || left.bytes().take(4).filter(|&b| b == b' ').count() == 4
        || left
            .chars_at(left.len())
            .reversed()
            .next()
            .is_some_and(input::bad_left)
        || (left.chunks().any(|s| s.contains('`')) && input::inside_ticks(left.bytes()))
    {
        return (Context::Other, checkpoint);
    }
    (Context::Eligible, checkpoint)
}

// Consume complete lines up to the current line. A marker or its trailing
// whitespace can span rope chunks. Keep only the run and indentation.
fn fences(text: &Rope, checkpoint: Checkpoint, end: usize) -> Option<(char, usize)> {
    let mut open = checkpoint.open;
    if checkpoint.offset == end {
        return open;
    }
    let (mut indent, mut mark, mut count, mut trailing, mut other) = (0, ' ', 0, false, false);
    for chunk in text.slice(checkpoint.offset..end).chunks() {
        for part in chunk.split_inclusive('\n') {
            if !other {
                for c in part.chars() {
                    match c {
                        ' ' if count == 0 && indent < 3 => indent += 1,
                        '`' | '~' if !trailing && (count == 0 || mark == c) => {
                            mark = c;
                            count += 1;
                        }
                        _ if count > 0 && c.is_whitespace() => trailing = true,
                        _ => {
                            other = true;
                            break;
                        }
                    }
                }
            }
            if part.ends_with('\n') {
                if count >= 3 {
                    match open {
                        None => open = Some((mark, count)),
                        Some((kind, n)) if kind == mark && count >= n && !other => open = None,
                        _ => {}
                    }
                }
                (indent, mark, count, trailing, other) = (0, ' ', 0, false, false);
            }
        }
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compare(cache: &Cache, rope: &Rope, caret: usize, version: u64, layout: usize) {
        let text = rope.to_string();
        let token = input::parse(&text, caret);
        let expected = token
            .as_ref()
            .filter(|t| t.trigger == input::Trigger::Mention('@'))
            .map(|t| t.query);
        let result = cache.probe(rope, caret, version, layout);
        let actual = match &result {
            Probe::Query(q) => Some(q.as_str()),
            _ => None,
        };
        assert_eq!(
            actual, expected,
            "caret {caret}, version {version}, layout {layout}"
        );
        if let Probe::Query(q) = result {
            assert_eq!(token.unwrap().range, caret - q.len() - 1..caret);
        } else if result == Probe::Suppressed {
            assert!(token.is_none());
            assert!(super::super::syntax::suggestions(&text, caret).is_empty());
        }
    }

    #[test]
    fn incrementally_extends_queries_and_rechecks_suffixes_and_caret() {
        let cache = Cache::default();
        let mut text = Rope::from(format!("{} @，后文", "中文".repeat(4000)).as_str());
        let at = text.len() - "@，后文".len();
        let mut caret = at + 1;
        compare(&cache, &text, caret, 0, 0);
        for (i, ch) in "操作系统资料abc".chars().enumerate() {
            text.insert_char(caret, ch);
            cache.advance(
                i as u64,
                i + 1,
                text.len(),
                caret,
                caret,
                caret + ch.len_utf8(),
            );
            assert_eq!(cache.0.get().unwrap().at, at);
            caret += ch.len_utf8();
            for pos in [caret, at + 1, caret - ch.len_utf8(), caret + 3, caret] {
                compare(&cache, &text, pos, (i + 1) as u64, i + 1);
            }
        }
        text.remove(caret..caret + 3);
        text.insert(caret, "续");
        cache.advance(9, 10, text.len(), caret, caret + 3, caret + 3);
        compare(&cache, &text, caret, 10, 10);
        text.remove(at + 1..caret);
        cache.advance(10, 11, text.len(), at + 1, caret, at + 1);
        compare(&cache, &text, at + 1, 11, 11);
        assert!(std::mem::size_of::<Cache>() <= 64);
    }

    #[test]
    fn rejects_changed_fences_silent_replacements_and_untrusted_edits() {
        let cache = Cache::default();
        let mut source = format!("~~~rs\n{}\n~~~\n @资料", "正文".repeat(4096));
        let at = source.rfind("~~~").unwrap();
        for (i, marker) in ["~~~", "```", "~~~", "~~ ", "~~~"].iter().enumerate() {
            source.replace_range(at..at + 3, marker);
            if i > 0 {
                cache.advance(i as u64 - 1, i, source.len(), at, at + 3, at + 3);
                assert!(cache.0.get().unwrap().context.is_none());
            }
            compare(
                &cache,
                &Rope::from(source.as_str()),
                source.len(),
                i as u64,
                i,
            );
        }
        // Same caret, length and input version; set_value changed the display map.
        source.replace_range(at..at + 3, "xxx");
        compare(&cache, &Rope::from(source.as_str()), source.len(), 4, 5);
        for (version, layout, start, old, new) in [
            (4, 7, source.len(), source.len(), source.len()),
            (4, 6, 0, source.len(), source.len()),
            (3, 6, source.len(), source.len(), source.len()),
            (4, 6, source.len(), source.len(), 0),
        ] {
            cache.advance(version, layout, source.len(), start, old, new);
            assert!(cache.0.get().is_none());
            compare(&cache, &Rope::from(source.as_str()), source.len(), 4, 5);
        }
        cache.clear();
        assert!(cache.0.get().is_none());
    }

    #[test]
    fn cold_scan_matches_parser_across_split_fences_commands_and_escaped_ticks() {
        for pad in [
            0, 1, 480, 981, 982, 983, 984, 985, 986, 987, 988, 989, 990, 991, 992, 993, 994, 995,
            996, 997, 998, 999, 1000, 2048,
        ] {
            for before in [
                "~~~rs\r\n中文\r\n~~~  \r\n",
                "   ````\n```\n",
                "~~~\n~~~x\n",
                "~~~\n~~~\u{3000}\n",
                "    ~~~\n",
                "`代码",
                "\\`",
                "``内`容``",
                "    ",
                "\t",
                "邮箱x",
                " /ask ",
                "",
            ] {
                let prefix = format!("{}{} @资料", "\n".repeat(pad), before);
                let line = format!("{prefix}，后文");
                let rope = Rope::from(line.as_str());
                let cache = Cache::default();
                for caret in [prefix.len() - 6, prefix.len() - 3, prefix.len()] {
                    compare(&cache, &rope, caret, 0, 0);
                }
            }
        }
    }
}
