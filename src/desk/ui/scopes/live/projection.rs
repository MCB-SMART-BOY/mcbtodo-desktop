//! Every visible run is an exact UTF-8 slice. Never reconstruct source from
//! normalized mdast text (escapes, entities, whitespace and aliases matter).
use super::{Range, blocks, lists, prose};
use ::markdown::mdast::Node;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum Fence {
    #[default]
    None,
    Opening(usize),
    Code,
    Closing,
    Grid(blocks::Columns),
    Cell {
        header: bool,
    },
    Rule,
    Equation {
        first: usize,
        last: usize,
    },
    Hidden,
    BeforeHeading,
    Callout {
        bg: u32,
        fg: u32,
        first: bool,
        last: bool,
    },
}

// The editor parses only lines that need shapes. Carry literal block state
// through the skipped lines, including info strings and longer code fences.
pub(super) fn fences(text: &str) -> Vec<Fence> {
    let mut open = None;
    let lines: Vec<_> = text.split('\n').collect();
    let mut fences: Vec<_> = lines
        .iter()
        .copied()
        .map(|line| {
            let trimmed = line.trim_start();
            if let Some((marker, size)) = open {
                let tail = trimmed.trim_start_matches(marker);
                if trimmed.len() - tail.len() >= size && tail.trim().is_empty() {
                    open = None;
                    return Fence::Closing;
                }
                return Fence::Code;
            }
            if let Some(marker @ ('`' | '~' | '$')) = trimmed.chars().next() {
                let rest = trimmed.trim_start_matches(marker);
                let n = trimmed.len() - rest.len();
                if (marker == '$' && n >= 2 && rest.trim().is_empty())
                    || (marker != '$' && n >= 3 && !(marker == '`' && rest.contains('`')))
                {
                    open = Some((marker, n));
                    return Fence::Opening(line.len() - rest.len());
                }
            }
            Fence::None
        })
        .collect();
    blocks::structure(&lines, &mut fences);
    fences
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub link: bool,
    pub code: bool,
    pub marker: bool,
    pub highlight: bool,
    pub math: bool,
    pub ellipsis: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Run {
    pub bytes: Range<usize>,
    pub start: usize,
    pub style: Style,
    pub label: Option<String>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Projection {
    pub runs: Vec<Run>,
    pub heading: u8,
    pub quote: bool,
    pub bullet: bool,
    pub indent: usize,
    pub rule: bool,
    pub check: Option<usize>,
    pub code: bool,
    pub images: Vec<(String, usize)>,
    pub len: usize,
}

// Only admit a nonempty paragraph whose shape is independent of selection.
// ASCII punctuation is opt-in: e.g. dots can start GFM www links or lists,
// colons can introduce URLs or embedded PNG data, and ^ marks paragraph IDs.
pub(super) fn plain(line: &str, fence: Fence) -> bool {
    if fence != Fence::None
        || line.is_empty()
        || line.starts_with([' ', '\u{feff}'])
        || line.ends_with(' ')
    {
        return false;
    }
    line.bytes().enumerate().all(|(i, b)| match b {
        0x80..=0xff | b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => true,
        b' ' | b',' | b'!' | b'?' | b'\'' | b'"' => true,
        b'.' if i > 0 => !matches!(line.as_bytes()[i - 1], b'0'..=b'9' | b'w' | b'W'),
        _ => false,
    })
}

impl Projection {
    #[cfg(test)]
    pub fn new(line: &str, active: &[Range<usize>], fence: Fence) -> Self {
        Self::with_notes(line, active, fence, &BTreeSet::new())
    }

    pub fn with_notes(
        line: &str,
        active: &[Range<usize>],
        fence: Fence,
        notes: &BTreeSet<String>,
    ) -> Self {
        if plain(line, fence) {
            return Self {
                runs: vec![Run {
                    bytes: 0..line.len(),
                    start: 0,
                    style: Style::default(),
                    label: None,
                }],
                len: line.len(),
                ..Self::default()
            };
        }
        Self::parse_line(line, active, fence, notes)
    }

    fn parse_line(
        line: &str,
        active: &[Range<usize>],
        fence: Fence,
        notes: &BTreeSet<String>,
    ) -> Self {
        let mut p = Builder {
            line,
            active,
            pos: 0,
            view: Self::default(),
        };
        let mut style = Style::default();
        if matches!(fence, Fence::Grid(_) | Fence::Rule) {
            // A focused table row edits the pipes and source cells in situ.
            style.code = true;
        } else if !matches!(
            fence,
            Fence::None | Fence::Callout { .. } | Fence::Cell { .. } | Fence::BeforeHeading
        ) {
            p.view.code = true;
            style.code = true;
            match fence {
                Fence::Opening(end) => p.marker(end, !p.active.is_empty()),
                Fence::Closing => p.marker(line.len(), !p.active.is_empty()),
                _ => {}
            }
        } else {
            // mdast resolves references only with an actual definition.
            // Attach just the matching definitions to the parse input, then
            // project nodes from the original line only.
            let mut supplied = String::new();
            if !notes.is_empty() && line.contains("[^") {
                for fragment in line.split("[^").skip(1) {
                    if let Some((id, suffix)) = fragment.split_once(']')
                        && !suffix.starts_with(':')
                        && notes.contains(&id.to_lowercase())
                    {
                        supplied.push_str(&format!("\n\n[^{id}]: x"));
                    }
                }
            }
            let input;
            let raw = if supplied.is_empty() {
                line
            } else {
                input = format!("{line}{supplied}");
                &input
            };
            if let Some(Node::Root(root)) = prose::parse(raw) {
                for node in &root.children {
                    p.node(node, style);
                }
            }
        }
        p.push(line.len(), style);
        p.view
    }

    // At a formatting boundary a single visual position can represent two
    // offsets. Resolve it towards the glyph the pointer actually landed on.
    pub fn source(&self, index: usize, left: bool) -> usize {
        let i = self
            .runs
            .partition_point(|r| r.start < index || (!left && r.start == index));
        self.runs.get(i.saturating_sub(1)).map_or(0, |r| {
            if r.label.is_some() {
                r.bytes.start + 1
            } else if r.style.math {
                r.bytes.start
            } else {
                r.bytes.start + index.saturating_sub(r.start).min(r.bytes.len())
            }
        })
    }

    pub fn display(&self, source: usize) -> usize {
        let i = self.runs.partition_point(|r| r.bytes.end <= source);
        self.runs
            .get(i)
            .map_or(self.len, |r| r.start + source.saturating_sub(r.bytes.start))
    }
}

struct Builder<'a> {
    line: &'a str,
    active: &'a [Range<usize>],
    pos: usize,
    view: Projection,
}

impl Builder<'_> {
    fn push(&mut self, end: usize, style: Style) {
        // A temporarily incomplete image (e.g. deleting its closing bracket)
        // is just mdast Text. Protect that editing path from huge payloads too.
        const PNG: &str = "data:image/png;base64,";
        while let Some(at) = self.line.get(self.pos..end).and_then(|s| s.find(PNG)) {
            let payload = self.pos + at + PNG.len();
            let size = self.line[payload..end]
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || b"+/=".contains(b))
                .count();
            self.run(payload, style);
            if size > 64 {
                let stop = payload + size;
                for caret in self
                    .active
                    .iter()
                    .filter(|r| r.is_empty() && r.start >= payload && r.start <= stop)
                {
                    self.elide(caret.start.saturating_sub(16).max(payload));
                    self.run((caret.start + 16).min(stop), style);
                }
                self.elide(stop);
            }
        }
        self.run(end, style);
    }

    fn elide(&mut self, stop: usize) {
        if self.pos + 3 < stop {
            // Three ASCII bytes and one U+2026 have equal UTF-8 length.
            self.run(
                self.pos + 3,
                Style {
                    marker: true,
                    ellipsis: true,
                    ..Default::default()
                },
            );
            self.pos = stop;
        } else {
            self.run(stop, Style::default());
        }
    }

    fn run(&mut self, end: usize, style: Style) {
        if end <= self.pos || !self.line.is_char_boundary(end) {
            return;
        }

        self.view.runs.push(Run {
            bytes: self.pos..end,
            start: self.view.len,
            style,
            label: None,
        });
        self.view.len += end - self.pos;
        self.pos = end;
    }
    // At either outer boundary the insertion point is in the surrounding
    // prose. Crossing even one delimiter by arrow key reveals the whole
    // pair. Recursing this way opens ancestors but never unrelated siblings.
    fn touches(&self, start: usize, end: usize) -> bool {
        self.active.iter().any(|r| r.start < end && start < r.end)
    }
    fn marker(&mut self, end: usize, show: bool) {
        if show {
            self.push(
                end,
                Style {
                    marker: true,
                    ..Default::default()
                },
            );
        } else if end > self.pos && self.line.is_char_boundary(end) {
            self.pos = end;
        }
    }

    fn label(&mut self, end: usize, text: String, style: Style) {
        if self.pos >= end || !self.line.is_char_boundary(end) {
            return;
        }
        let len = text.len();
        self.view.runs.push(Run {
            bytes: self.pos..end,
            start: self.view.len,
            style,
            label: Some(text),
        });
        self.pos = end;
        self.view.len += len;
    }

    fn node(&mut self, n: &Node, mut style: Style) {
        let Some(pos) = n.position() else { return };
        let (start, end) = (pos.start.offset, pos.end.offset);
        let Some(src) = self.line.get(start..end) else {
            return;
        };
        self.push(start, style);
        let kids = n.children().map_or(&[][..], Vec::as_slice);
        let mut delimiters = false;
        let show = match n {
            Node::Heading(_) | Node::ListItem(_) | Node::Blockquote(_) => !self.active.is_empty(),
            _ => self.touches(start, end),
        };
        match n {
            Node::ThematicBreak(_) if self.active.is_empty() => {
                self.view.rule = true;
                self.marker(end, false);
            }
            Node::Heading(h) => {
                self.view.heading = h.depth;
                style.bold = true;
                delimiters = true;
            }
            Node::Blockquote(_) => {
                self.view.quote = true;
                delimiters = true;
                if !show
                    && let Some(kind) = prose::callout(src)
                    && let Some(i) = src.find("[!")
                {
                    self.marker(start + i, false);
                    let (label, _, _) = prose::render::callout_style(kind);
                    self.label(
                        start + i + kind.len() + 3,
                        label.to_owned(),
                        Style {
                            bold: true,
                            ..style
                        },
                    );
                }
            }
            Node::ListItem(task) => {
                if let Some(list) = lists::item(self.line) {
                    if !show {
                        self.view.indent = list.marker.start;
                    }
                    if task.checked.is_some() && list.check.is_some() {
                        if !show {
                            self.view.check = list.check;
                        }
                        self.marker(list.marker.end, show);
                        style.strike = task.checked == Some(true);
                    } else if src.trim_start().starts_with(['-', '*', '+']) {
                        self.view.bullet = !show;
                        self.marker(list.marker.start + 1, show);
                    }
                }
            }
            Node::Strong(_) => {
                style.bold = true;
                delimiters = true;
            }
            Node::Emphasis(_) => {
                style.italic = true;
                delimiters = true;
            }
            Node::Delete(_) => {
                style.strike = true;
                delimiters = true;
            }
            Node::Link(_) | Node::LinkReference(_) => {
                style.link = true;
                delimiters = true;
            }
            Node::FootnoteReference(note) if !show => {
                self.label(
                    end,
                    prose::footnote(&note.identifier),
                    Style {
                        link: true,
                        ..style
                    },
                );
            }
            Node::FootnoteDefinition(note) => {
                if let Some((prefix, _)) = src.split_once("]:") {
                    let limit = start + prefix.len() + 2;
                    if !self.touches(start, limit) {
                        self.label(
                            limit,
                            prose::footnote_return(&note.identifier),
                            Style {
                                link: true,
                                ..style
                            },
                        );
                    }
                }
            }
            Node::Text(t) if !style.link && src == t.value => {
                if end == self.line.len()
                    && let Some(id) = prose::paragraph_id(src)
                {
                    let marker = src.trim_end().len() - id.len();
                    self.inline(&src[..marker], start, style);
                    self.push(start + marker, style);
                    self.marker(end, self.touches(start + marker, end));
                } else {
                    self.inline(src, start, style);
                }
            }
            Node::InlineCode(_) | Node::InlineMath(_) => {
                style.code = true;
                style.math = !show && matches!(n, Node::InlineMath(_)) && src.len() <= 4096;
                let mark = if matches!(n, Node::InlineMath(_)) {
                    '$'
                } else {
                    '`'
                };
                let len = src.len() - src.trim_start_matches(mark).len();
                if len * 2 < src.len() {
                    self.marker(start + len, show);
                    self.push(end - len, style);
                    self.marker(end, show);
                }
            }
            Node::Code(_) | Node::Math(_) => {
                self.view.code = true;
                style.code = true;
            }
            Node::Image(img) => {
                style.link = true;
                if img.url.starts_with("data:image/png;base64,")
                    && let Some(open) = src.find("](")
                {
                    self.view.images.push((img.url.clone(), start + 2));
                    self.marker(start + 2, show);
                    self.push(start + open, style);
                    self.marker(end, show);
                } else if !img.alt.is_empty()
                    && src.get(2..2 + img.alt.len()) == Some(img.alt.as_str())
                {
                    self.marker(start + 2, show);
                    self.push(start + 2 + img.alt.len(), style);
                    self.marker(end, show);
                }
            }
            _ => {}
        }
        if delimiters && let Some(first) = kids.first().and_then(Node::position) {
            self.marker(first.start.offset, show);
        }
        for child in kids {
            self.node(child, style);
        }
        if delimiters && !kids.is_empty() {
            self.marker(end, show);
        }
        self.push(end, style);
    }

    fn inline(&mut self, text: &str, base: usize, style: Style) {
        let mut cursor = 0;
        while let Some((before, rest)) = text[cursor..].split_once("==") {
            let Some((marked, _)) = rest.split_once("==") else {
                break;
            };
            let start = cursor + before.len();
            let end = start + marked.len() + 4;
            self.wiki(before, base + cursor, style);
            self.push(base + start, style);
            let show = self.touches(base + start, base + end);
            self.marker(base + start + 2, show);
            let highlight = Style {
                highlight: true,
                ..style
            };
            self.wiki(marked, base + start + 2, highlight);
            self.push(base + end - 2, highlight);
            self.marker(base + end, show);
            cursor = end;
        }
        self.wiki(&text[cursor..], base + cursor, style);
    }

    fn wiki(&mut self, text: &str, base: usize, style: Style) {
        let mut offset = base;
        for segment in text.split_inclusive("]]") {
            offset += segment.len();
            let Some((_, raw)) = segment.strip_suffix("]]").and_then(|s| s.rsplit_once("[["))
            else {
                continue;
            };
            let (target, name) = raw.split_once('|').unwrap_or((raw, ""));
            if target.trim().is_empty() {
                continue;
            }
            let (inset, shown) = if name.trim().is_empty() {
                (0, target)
            } else {
                (target.len() + 1, name)
            };
            let from = offset - 2 - raw.len();
            if self.line[..from - 2]
                .bytes()
                .rev()
                .take_while(|&b| b == b'\\')
                .count()
                % 2
                == 1
            {
                continue;
            }
            let start = from + inset + shown.len() - shown.trim_start().len();
            let begin = from - 2 - usize::from(self.line[..from - 2].ends_with('!'));
            let show = self.touches(begin, offset);
            self.push(begin, style);
            self.marker(start, show);
            self.push(
                start + shown.trim().len(),
                Style {
                    link: true,
                    ..style
                },
            );
            self.marker(offset, show);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_matches_parser_and_preserves_utf8_boundaries() {
        let long = "汉".repeat(1353);
        let notes = BTreeSet::from(["note".to_owned()]);
        for line in [
            &long[..],
            "中文，English  123！👩‍🔧e\u{301}",
            "What's up, world?",
            "中",
            "Hello. This is a sentence.",
            "全角　空格",
        ] {
            assert!(plain(line, Fence::None));
            let end = line.len();
            for active in [
                vec![],
                vec![0..0, end..end],
                std::iter::once(0..end).collect(),
            ] {
                let view = Projection::with_notes(line, &active, Fence::None, &notes);
                assert_eq!(
                    view,
                    Projection::parse_line(line, &active, Fence::None, &notes)
                );
                for i in (0..=end).filter(|&i| line.is_char_boundary(i)) {
                    assert_eq!(view.display(i), i);
                    assert_eq!(view.source(i, true), i);
                    assert_eq!(view.source(i, false), i);
                }
            }
        }
    }

    #[test]
    fn syntax_and_context_stay_on_the_parser_path() {
        for line in [
            "",
            "    code",
            "a  ",
            "\tcode",
            "\u{feff}# h",
            "a\rb",
            "1. item",
            "- [ ] task",
            "> q",
            "**b**",
            "_i_",
            "~~s~~",
            "==h==",
            "`c`",
            "$x$",
            "[[p]]",
            "a ^id",
            "[^note]",
            "www.example.org",
            "visit WWW.example.org",
            "a@b.com",
            "https://example.org",
            "data:image/png;base64,abc",
            "&amp;",
            "a|b",
        ] {
            assert!(!plain(line, Fence::None), "{line:?}");
        }
        for fence in [
            Fence::Code,
            Fence::Cell { header: true },
            Fence::Hidden,
            Fence::BeforeHeading,
        ] {
            assert!(!plain("普通文字", fence));
        }
    }

    #[test]
    #[ignore = "manual projection timing only, excludes shaping and painting"]
    fn measure_plain_typing() {
        use std::{hint::black_box, time::Instant};
        let text = "汉".repeat(1353);
        let notes = BTreeSet::new();
        for fast in [true, false] {
            let start = Instant::now();
            for end in (3..=text.len()).step_by(3) {
                let line = &text[..end];
                let caret = end..end;
                let active = std::slice::from_ref(&caret);
                black_box(if fast {
                    Projection::with_notes(line, active, Fence::None, &notes)
                } else {
                    Projection::parse_line(line, active, Fence::None, &notes)
                });
            }
            eprintln!("fast={fast} {:?}", start.elapsed());
        }
    }

    fn visible(s: &str, active: bool) -> (Projection, String) {
        let p = Projection::new(s, active.then_some(0..s.len()).as_slice(), Fence::None);
        let display: String = p.runs.iter().map(|r| &s[r.bytes.clone()]).collect();
        (p, display)
    }

    fn at(s: &str, range: Range<usize>) -> String {
        let p = Projection::new(s, std::slice::from_ref(&range), Fence::None);
        for i in range.start..=range.end {
            if s.is_char_boundary(i) {
                let shown = p.display(i);
                assert!(
                    p.source(shown, true) == i || p.source(shown, false) == i,
                    "caret at {i} in {s}"
                );
            }
        }
        p.runs.iter().map(|r| &s[r.bytes.clone()]).collect()
    }

    #[test]
    fn only_touched_spans_and_their_ancestors_open() {
        let line = "沿河 **春风**，*杨柳* 和 ~~旧站~~，[[文档|别名]] 与 `code`。";
        let start = line.find("**").unwrap();
        let end = line.find("，").unwrap();
        let folded = "沿河 春风，杨柳 和 旧站，别名 与 code。";
        let open = "沿河 **春风**，杨柳 和 旧站，别名 与 code。";
        for i in [start - 1, start, end, end + 3] {
            assert_eq!(at(line, i..i), folded);
        }
        for i in [start + 1, start + 2, start + 5, end - 2, end - 1] {
            assert_eq!(at(line, i..i), open);
        }
        let alias = line.find('名').unwrap();
        assert_eq!(
            at(line, alias..alias),
            "沿河 春风，杨柳 和 旧站，[[文档|别名]] 与 code。"
        );
        let willow = line.find('柳').unwrap();
        assert_eq!(
            at(line, start + 5..willow),
            "沿河 **春风**，*杨柳* 和 旧站，别名 与 code。"
        );
        let nested = "> **春天 *杨柳* 和 `code`** 及 ~~旧站~~";
        let i = nested.find('柳').unwrap();
        assert_eq!(at(nested, i..i), "> **春天 *杨柳* 和 code** 及 旧站");
    }

    #[test]
    fn two_carets_do_not_open_the_unselected_span_between_them() {
        let s = "**甲** 和 *乙* 与 [[标题|丙]]";
        let a = s.find('甲').unwrap();
        let b = s.find('丙').unwrap();
        let p = Projection::new(s, &[a..a, b..b], Fence::None);
        let out: String = p.runs.iter().map(|r| &s[r.bytes.clone()]).collect();
        assert_eq!(out, "**甲** 和 乙 与 [[标题|丙]]");
    }

    #[test]
    fn hidden_edges_map_to_the_glyph_you_clicked() {
        let s = "## **🌷春**和[[页面#小节|山谷]]";
        let (p, out) = visible(s, false);
        assert_eq!(out, "🌷春和山谷");
        assert_eq!(p.heading, 2);
        assert_eq!(p.source(0, false), 5);
        assert_eq!(p.source("🌷春".len(), true), s.find("**和").unwrap());
        assert_eq!(p.source("🌷春".len(), false), s.find('和').unwrap());
        assert_eq!(p.source("🌷春和".len(), false), s.find('山').unwrap());
        assert_eq!(p.source(out.len(), false), s.find("]]").unwrap());
        assert!(p.runs.iter().any(|r| r.style.bold && r.style.link));
    }
    #[test]
    fn raw_lines_are_identity_even_for_escapes_or_incomplete_edits() {
        for s in [
            "",
            "## 标题 ##",
            "> 引用",
            "- [x] **好**",
            "你好 [[未完",
            "\\[[转义]] &amp;",
            "### 👩‍🔧\t文字",
            "![图](a.png)",
            "~~删~~ `code`",
            " [**链接**](https://example.org)",
            "    四空格",
        ] {
            let (p, out) = visible(s, true);
            assert_eq!(out, s);
            for i in (0..=s.len()).filter(|&i| s.is_char_boundary(i)) {
                assert_eq!(p.source(i, false), i);
                assert_eq!(p.display(i), i);
            }
        }
    }
    #[test]
    fn parse_wiki_only_in_unescaped_prose() {
        for (s, out) in [
            ("**春🌷**和", "**春🌷**和"),
            ("看[[春]]和[[#^id|谷]]", "看春和谷"),
            ("`[[图]]`", "[[图]]"),
            ("\\[[忽略]]", "\\[[忽略]]"),
            ("[示例](https://a/[[b]])", "示例"),
            ("- [X] ~~完成~~", "完成"),
            ("> 引用 *斜体* 和 **强调**", "引用 斜体 和 强调"),
            ("![[ 附件 ]]", "附件"),
            ("  - [x] 核对", "核对"),
            ("==字幕==、[[标题|别名]]", "字幕、别名"),
        ] {
            assert_eq!(visible(s, false).1, out, "{s}");
        }
    }
    #[test]
    fn fenced_examples_preserve_brackets_and_tasks() {
        use Fence::*;
        let f = fences("~~~~md\n~~~\n- [ ] [[x]]\n~~~~ extra\n~~~~\n$$\nx\n$$\n");
        assert_eq!(
            f,
            [
                Opening(4),
                Code,
                Code,
                Code,
                Closing,
                Equation { first: 5, last: 7 },
                Equation { first: 5, last: 7 },
                Equation { first: 5, last: 7 },
                None
            ]
        );
        let p = Projection::new("- [ ] [[x]]", &[], f[2]);
        assert!(p.check.is_none());
        assert_eq!(p.runs[0].bytes, 0..11);
    }
}

#[test]
fn png_payload_is_bounded_in_live_mode_even_when_selecting_all() {
    for alt in ["图标", ""] {
        let src = format!("![{alt}](data:image/png;base64,{})", "a".repeat(8192));
        let halfway = src.len() / 2;
        let incomplete = Projection::new(
            &src[..src.len() - 1],
            std::slice::from_ref(&(halfway..halfway)),
            Fence::None,
        );
        assert!(incomplete.len < 100);
        assert_eq!(
            incomplete.source(incomplete.display(halfway), false),
            halfway
        );
        for active in [None, Some(0..src.len()), Some(halfway..halfway), Some(2..2)] {
            let p = Projection::new(&src, active.as_slice(), Fence::None);
            assert!(p.images.len() == 1 && p.len < 100, "{}", p.len);
            if active == Some(halfway..halfway) {
                assert_eq!(p.source(p.display(halfway), false), halfway);
            }
        }
    }
}

#[test]
fn note_labels_keep_reference_boundaries_and_ignore_code() {
    let notes = BTreeSet::from(["1".to_string()]);
    for (line, cursor, shown) in [
        ("现场[^1]，再看[^2]。", None, "现场①，再看[^2]。"),
        ("现场[^1]，再看[^2]。", Some(8), "现场[^1]，再看[^2]。"),
        ("[^1]: 片尾字幕", None, "↑ ① 片尾字幕"),
        ("[^1]: 片尾字幕", Some(2), "[^1]: 片尾字幕"),
        ("> [!TIP] 放映前", None, "提示 放映前"),
        ("> [!TIP] 放映前", Some(3), "> [!TIP] 放映前"),
        ("现场 ^投票", None, "现场 "),
        ("`[^1]`", None, "[^1]"),
    ] {
        let p = Projection::with_notes(line, cursor.map(|i| i..i).as_slice(), Fence::None, &notes);
        let text: String = p
            .runs
            .iter()
            .map(|r| r.label.as_deref().unwrap_or(&line[r.bytes.clone()]))
            .collect();
        assert_eq!(text, shown, "{line}");
    }
}
