//! Journal syntax shared by the document reader and inert Markdown views.
//! Spans index the original UTF-8 source, never an editable copy.
use super::{MarkdownParseContext, Node};
use std::{borrow::Cow, ops::Range};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Token {
    Jump {
        target: String,
        label: String,
        embed: bool,
    },
    Mark(String),
    Math(String),
    Literal(String),
}

fn link(raw: &str, embed: bool) -> Option<Token> {
    let (name, alias) = raw.split_once('|').unwrap_or((raw, raw));
    let name = name.trim();
    if name.is_empty() || name.contains(['[', ']', '\n', '\r']) {
        return None;
    }
    let label = if alias.trim().is_empty() {
        name
    } else {
        alias.trim()
    };
    Some(Token::Jump {
        target: name.into(),
        label: label.into(),
        embed,
    })
}

pub(crate) fn callout(raw: &str) -> Option<&str> {
    let (name, _) = raw
        .trim_start()
        .strip_prefix('>')?
        .trim_start()
        .strip_prefix("[!")?
        .split_once(']')?;
    (name.len() <= 30 && name.chars().all(|c| c.is_ascii_alphabetic() || c == '-')).then_some(name)
}

pub(crate) fn tokens(line: &str) -> Vec<(Range<usize>, Token)> {
    let mut found = Vec::new();
    let mut cursor = 0;
    while let Some(rest) = line.get(cursor..) {
        let Some(at) = rest.find(['[', '=']) else {
            break;
        };
        let begin = cursor + at;
        cursor = begin + 1;
        if line[..begin]
            .bytes()
            .rev()
            .take_while(|b| *b == b'\\')
            .count()
            % 2
            == 1
        {
            continue;
        }
        let raw = &line[begin..];
        let pair = if raw.starts_with("[[") {
            "]]"
        } else if raw.starts_with("==") {
            "=="
        } else {
            continue;
        };
        let Some((body, _)) = raw[2..].split_once(pair) else {
            break;
        };
        let end = begin + body.len() + 4;
        let embed = pair == "]]" && line[..begin].ends_with('!');
        let token = if pair == "]]" {
            link(body, embed)
        } else {
            (!body.is_empty()).then(|| Token::Mark(body.into()))
        };
        if let Some(t) = token {
            found.push((begin - usize::from(embed)..end, t));
            cursor = end;
        }
    }
    found
}

// A hard break inserts bytes at an empty range. A journal token replaces only
// the original text slice. The two sets of ranges cannot overlap.
pub(super) type Edits = Vec<(Range<usize>, Cow<'static, str>)>;

pub(super) fn possible(source: &str) -> bool {
    (source.contains("[[") && source.contains("]]"))
        || (source.contains("[!") && source.contains(']'))
        || source.match_indices("==").nth(1).is_some()
}

// Streaming full-document reparses are expensive. A complete pair outside
// an ordinary fence is necessary, never sufficient: the AST still decides.
pub(super) fn streaming_candidate(source: &str) -> bool {
    if !possible(source) {
        return false;
    }
    let mut fence = None;
    for line in source.lines() {
        let line = line.trim_start();
        if let Some((marker, count)) = fence {
            let rest = line.trim_start_matches(marker);
            if line.len() - rest.len() >= count && rest.trim().is_empty() {
                fence = None;
            }
        } else if line.starts_with("```") || line.starts_with("~~~") {
            let marker = line.as_bytes()[0] as char;
            fence = Some((marker, line.len() - line.trim_start_matches(marker).len()));
        } else if line.split('`').step_by(2).any(candidate) {
            return true;
        }
    }
    false
}

fn candidate(text: &str) -> bool {
    if (text.contains("[[") && text.contains("]]")) || (text.contains("[!") && text.contains(']')) {
        return true;
    }
    let mut marks = text.match_indices("==");
    while let (Some((start, _)), Some((end, _))) = (marks.next(), marks.next()) {
        if highlightable(&text[..start], &text[start + 2..end], &text[end + 2..]) {
            return true;
        }
    }
    false
}

// Do not manufacture a link, URI, command, table separator, or raw HTML from
// a label. Native strong runs remain searchable, selectable and wrappable.
fn literal(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn equation_edge(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '=' | '_')
}

fn highlightable(before: &str, value: &str, after: &str) -> bool {
    !value.is_empty()
        && value.trim() == value
        && !value.starts_with(['=', '/'])
        && !value.contains("&&")
        && !value.contains("||")
        && !before.ends_with(equation_edge)
        && !after.starts_with(equation_edge)
}

fn inline(raw: &str, offset: usize, source: &str, edits: &mut Edits) {
    if !possible(raw) {
        return;
    }
    let mut base = offset;
    for line in raw.split_inclusive(['\n', '\r']) {
        for (range, token) in tokens(line) {
            let range = base + range.start..base + range.end;
            let before = &source[..range.start];
            let after = &source[range.end..];
            // The first backslash of an escape can precede the text node.
            if before.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1
                || source[range.clone()].contains('\\')
            {
                continue;
            }
            let value = match token {
                Token::Mark(value) if highlightable(before, &value, after) => {
                    let body = literal(&value);
                    if before.ends_with('*') || after.starts_with('*') {
                        body
                    } else {
                        format!("**{body}**")
                    }
                }
                Token::Jump { label, .. }
                    if !label.starts_with('/') && !label.chars().any(char::is_control) =>
                {
                    literal(&label)
                }
                _ => continue,
            };
            edits.push((range, value.into()));
        }
        base += line.len();
    }
}

pub(super) fn alert(node: &Node, cx: &MarkdownParseContext<'_>) -> Option<(Range<usize>, String)> {
    let Node::Blockquote(quote) = node else {
        return None;
    };
    let kind = callout(cx.node_source(node)?)?;
    let Node::Paragraph(p) = quote.children.first()? else {
        return None;
    };
    let first = p.children.first()?;
    let Node::Text(t) = first else { return None };
    let start = t.position.as_ref()?.start.offset;
    let marker = format!("[!{kind}]");
    if kind.is_empty() || !cx.node_source(first)?.starts_with(&marker) {
        return None;
    }
    let label = match kind.to_ascii_lowercase().as_str() {
        "tip" | "success" => "提示",
        "warning" | "caution" => "注意",
        "danger" | "error" => "警告",
        "note" | "info" => "笔记",
        _ => kind,
    };
    Some((start..start + marker.len(), format!("**{label}**")))
}

pub(super) fn collect(node: &Node, cx: &MarkdownParseContext<'_>, edits: &mut Edits) {
    match node {
        Node::Text(t) => {
            if let (Some(pos), Some(raw)) = (&t.position, cx.node_source(node)) {
                inline(raw, pos.start.offset, cx.source(), edits);
            }
            return;
        }
        Node::Blockquote(_) => {
            if let Some((range, label)) = alert(node, cx) {
                edits.push((range, label.into()));
            }
        }
        Node::Paragraph(_)
        | Node::Heading(_)
        | Node::Strong(_)
        | Node::Emphasis(_)
        | Node::Delete(_)
        | Node::List(_)
        | Node::ListItem(_)
        | Node::Table(_)
        | Node::TableRow(_)
        | Node::TableCell(_) => {}
        // No descent into links, references, images, code or math.
        _ => return,
    }
    for child in node.children().into_iter().flatten() {
        collect(child, cx, edits);
    }
}

#[cfg(test)]
mod tests;
