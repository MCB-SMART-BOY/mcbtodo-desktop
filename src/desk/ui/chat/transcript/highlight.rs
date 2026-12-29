// Adapted from gloridifice/e-agent b5b6c93, e-native-ui/src/content/code.rs.
// Copyright (c) 2026 Koiro(gloridifice), MIT. See THIRD-PARTY-NOTICES.md.
use gpui_kit::{HighlightStyle, base::text::CodeBlock, rgb};
use std::{
    ops::Range,
    sync::{Arc, LazyLock},
};
const MAX_BYTES: usize = 64 * 1024;
pub(super) type Spans = Vec<(Range<usize>, HighlightStyle)>;
type Highlighter = Arc<dyn Fn(&CodeBlock) -> Spans + Send + Sync>;

// Cached spans are shared across presets. Adjust their ink only when painting.
pub(super) fn styled(
    spans: &Spans,
    light: bool,
) -> impl Iterator<Item = (Range<usize>, HighlightStyle)> + '_ {
    spans.iter().cloned().map(move |(range, mut style)| {
        if light && let Some(color) = &mut style.color {
            color.l = color.l.min(0.34);
        }
        (range, style)
    })
}

pub(super) fn fences(dark: bool) -> Highlighter {
    // TextView retains fence highlights by callback identity.
    static HIGHLIGHT: LazyLock<[Highlighter; 2]> = LazyLock::new(|| {
        [false, true].map(|light| {
            Arc::new(move |block: &CodeBlock| {
                let code = block.code();
                if code.len() > MAX_BYTES
                    || code.lines().any(|s| s.len() > 8192)
                    || code.lines().nth(2000).is_some()
                    || matches!(block.lang().as_deref(), Some("text" | "plain" | "txt"))
                {
                    return vec![];
                }
                let spans = highlight(&code);
                if light {
                    styled(&spans, true).collect()
                } else {
                    spans
                }
            }) as Highlighter
        })
    });
    HIGHLIGHT[usize::from(!dark)].clone()
}

pub(super) fn highlight(code: &str) -> Spans {
    let mut spans = Vec::new();
    let mut chars = code.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        let color = match ch {
            '/' if code[start..].starts_with("//") => {
                while chars.next_if(|(_, c)| *c != '\n').is_some() {}
                0x938b99
            }
            '\'' if chars.peek().is_some_and(|(_, c)| c.is_ascii_alphabetic())
                && code.as_bytes().get(start + 2) != Some(&b'\'') =>
            {
                0xc4b1f1
            }
            '"' | '\'' | '`' => {
                while let Some((_, c)) = chars.next() {
                    if c == '\\' {
                        chars.next();
                    } else if c == ch || c == '\n' {
                        break;
                    }
                }
                0xbbca9f
            }
            c if c.is_ascii_alphanumeric() || c == '_' => {
                while chars
                    .next_if(|(_, c)| c.is_ascii_alphanumeric() || *c == '_')
                    .is_some()
                {}
                let end = chars.peek().map_or(code.len(), |(i, _)| *i);
                match &code[start..end] {
                    "fn" | "pub" | "use" | "super" | "let" | "mut" | "match" | "mod" | "impl"
                    | "enum" | "struct" | "const" | "type" | "trait" | "async" | "await" | "if"
                    | "else" | "return" | "for" | "while" | "in" | "import" | "from" | "def"
                    | "function" | "class" | "new" | "var" | "export" => 0xffa783,
                    "true" | "false" | "null" => 0xc4b1f1,
                    "str" | "bool" | "usize" | "u32" | "i32" => 0xffcea8,
                    _ if c.is_ascii_digit() => 0xc4b1f1,
                    _ if c.is_ascii_uppercase() => 0xffcea8,
                    _ if code[end..].starts_with(['(', '!']) => 0xe6b6d2,
                    _ => continue,
                }
            }
            _ => continue,
        };
        let end = chars.peek().map_or(code.len(), |(i, _)| *i);
        spans.push((
            start..end,
            HighlightStyle {
                color: Some(rgb(color).into()),
                ..Default::default()
            },
        ));
    }
    spans
}

#[test]
fn literals_and_comments_remain_utf8_even_mid_chunk() {
    let sample = "let x=\"潮汐👩‍💻\"; // 片尾\nfn next()";
    let painted: Vec<_> = highlight(sample)
        .into_iter()
        .map(|(span, _)| &sample[span])
        .collect();
    assert_eq!(painted, ["let", "\"潮汐👩‍💻\"", "// 片尾", "fn", "next"]);
    for (end, _) in sample.char_indices() {
        assert!(
            highlight(&sample[..end])
                .into_iter()
                .all(|(r, _)| sample[..end].get(r).is_some())
        );
    }
}
