//! Work in UTF-8 byte offsets from the actual composer, never the rendered text.
use gpui_kit::component::input::{Rope, RopeExt};
use std::ops::Range;

const MAX_QUERY: usize = 1024;
// Mirrors the maximum candidate length in Recall::continuation.
pub(super) const HISTORY_LIMIT: usize = 512;

// Search only the bytes that could contain a valid sigil. The left edge
// can fall inside a UTF-8 character, so inspect raw bytes there.
pub(super) fn nearby_sigil(text: &Rope, caret: usize) -> Option<u8> {
    nearby(text, caret).map(|(sigil, _)| sigil)
}

pub(super) fn nearby(text: &Rope, caret: usize) -> Option<(u8, usize)> {
    if caret > text.len() {
        return None;
    }
    let start = caret.saturating_sub(MAX_QUERY + 1);
    let mut end = caret;
    while end > start {
        let (chunk, offset) = text.chunk(end - 1);
        let bytes = &chunk.as_bytes()[start.saturating_sub(offset)..end - offset];
        if let Some((distance, &b)) = bytes
            .iter()
            .rev()
            .enumerate()
            .find(|&(_, &b)| matches!(b, b'@' | b'$' | b'\n' | b' ' | b'\t'))
        {
            return matches!(b, b'@' | b'$').then_some((b, end - distance - 1));
        }
        end = offset;
    }
    None
}

pub(super) fn may_prepare(text: &Rope, caret: usize) -> bool {
    if caret > text.len()
        || text
            .as_str()
            .is_some_and(|s| !s.get(..caret).is_some_and(|prefix| prefix.contains('@')))
    {
        return false;
    }
    nearby_sigil(text, caret) == Some(b'@')
}

// For a short contiguous draft, parsing the borrowed slice directly is
// cheaper than walking the rope to decide whether to parse it.
pub(super) fn automatic(text: &Rope, caret: usize) -> bool {
    (text.len() < HISTORY_LIMIT && text.as_str().is_some_and(|s| s.is_char_boundary(caret)))
        || may_suggest(text, caret)
}

// Conservative rejection only. Recall entries offered as completions are
// at most 512 bytes and must extend the prefix. Phrase hints are shorter.
pub(super) fn may_suggest(text: &Rope, caret: usize) -> bool {
    if caret > text.len() || !text.is_char_boundary(caret) {
        return false;
    }
    if caret == text.len() && caret < HISTORY_LIMIT {
        return true;
    }
    if caret == 0 {
        return false;
    }
    if matches!(
        text.byte(caret - 1),
        b'[' | b'(' | b'*' | b'~' | b'=' | b'$'
    ) || nearby_sigil(text, caret).is_some()
        || text
            .chunks()
            .find_map(|chunk| chunk.trim_start().as_bytes().first())
            == Some(&b'/')
    {
        return true;
    }
    // Fence language names can follow arbitrarily many spaces.
    let start = caret - text.offset_to_point(caret).column;
    text.bytes_at(start)
        .take((caret - start).min(4))
        .find(|&b| b != b' ')
        .is_some_and(|b| matches!(b, b'`' | b'~'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Trigger<'a> {
    Command,
    Argument(&'a str),
    Mention(char),
}

pub(super) struct Token<'a> {
    pub trigger: Trigger<'a>,
    pub query: &'a str,
    pub range: Range<usize>,
}

fn marker(line: &str) -> Option<(char, usize)> {
    let trim = line.trim_start_matches(' ');
    if line.len() - trim.len() > 3 {
        return None;
    }
    let first = trim.chars().next()?;
    if !matches!(first, '`' | '~') {
        return None;
    }
    let count = trim.chars().take_while(|&c| c == first).count();
    (count >= 3).then_some((first, count))
}

/// A close must match the opening fence, including tilde/backtick and length.
pub(super) fn in_block(lines: &str) -> bool {
    let mut fence = None;
    for line in lines.lines() {
        if let Some((kind, len)) = marker(line) {
            match fence {
                None => fence = Some((kind, len)),
                Some((first, n)) if first == kind && len >= n && line.trim().len() == len => {
                    fence = None
                }
                _ => {}
            }
        }
    }
    fence.is_some()
}

pub(super) fn inside_ticks(text: impl Iterator<Item = u8>) -> bool {
    let mut active = 0;
    let mut bytes = text.peekable();
    while let Some(b) = bytes.next() {
        match b {
            b'\\' if active == 0 => {
                bytes.next();
            }
            b'`' => {
                let mut n = 1;
                while bytes.next_if_eq(&b'`').is_some() {
                    n += 1;
                }
                if active == 0 {
                    active = n
                } else if active == n {
                    active = 0
                }
            }
            _ => {}
        }
    }
    active != 0
}

pub(super) fn bad_left(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_+-./\\@$".contains(c)
}

pub(super) fn bad_right(c: char) -> bool {
    !c.is_whitespace() && !"，。！？、；：）】》”’),;!?]}".contains(c)
}

pub(super) fn invalid_query(q: &str) -> bool {
    q.len() > MAX_QUERY
        || q.contains(char::is_whitespace)
        || q.contains([
            '@', '$', '`', '，', '。', '！', '？', '、', '；', '：', '）', '】', '》', '”', '’',
            ')', ',', ';', '!', '?', ']', '}',
        ])
}

fn mention(prefix: &str) -> Option<Token<'_>> {
    let (previous, line) = prefix.rsplit_once('\n').unwrap_or(("", prefix));
    let at = line.rfind(['@', '$'])?;
    let before = &line[..at];
    let sigil = line[at..].chars().next()?;
    let q = &line[at + 1..];
    if invalid_query(q)
        || before.ends_with(bad_left)
        || line.starts_with("    ")
        || line.starts_with('\t')
        || sigil == '$'
            && (q.starts_with(|c: char| c.is_ascii_digit())
                || !q
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/')))
        || inside_ticks(before.bytes())
        || in_block(previous)
    {
        return None;
    }
    Some(Token {
        trigger: Trigger::Mention(sigil),
        query: q,
        range: prefix.len() - q.len() - 1..prefix.len(),
    })
}

pub(super) fn parse(text: &str, cursor: usize) -> Option<Token<'_>> {
    let prefix = text.get(..cursor)?;
    let trimmed = prefix.trim_start();
    if !trimmed.starts_with('/') {
        // Do not turn the prefix of an email, file or equation into a
        // mention while the caret is inside the existing token.
        if text[cursor..].starts_with(bad_right) {
            return None;
        }
        return mention(prefix);
    }
    let start = prefix.len() - trimmed.len();
    let end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let cmd = &trimmed[..end];
    if cmd[1..].contains('/') {
        return None;
    }
    if end == trimmed.len() {
        // Editing an existing invocation should replace only the command name.
        let rest = &text[cursor..];
        let name_end = cursor + rest.find(char::is_whitespace).unwrap_or(rest.len());
        if text[start + 1..name_end].contains('/') {
            return None;
        }
        return Some(Token {
            trigger: Trigger::Command,
            query: cmd,
            range: start..name_end,
        });
    }
    // Never rewrite a partially visible path, a middle argument or another line.
    if cursor != text.len() || trimmed.contains(['\r', '\n']) {
        return None;
    }
    let query = trimmed[end..].trim_start();
    Some(Token {
        trigger: Trigger::Argument(cmd),
        query,
        range: cursor - query.len()..cursor,
    })
}
