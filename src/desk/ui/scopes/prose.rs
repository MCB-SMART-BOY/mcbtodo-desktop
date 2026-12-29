//! Source positions and presentation share one GFM grammar. None of these
//! projections are a serialization format: saving always uses the editor.
use super::*;
use ::markdown::{ParseOptions, mdast::Node};
use std::{ops::Range, sync::Arc};
pub(in crate::desk::ui) mod formula;
pub(super) mod render;
pub(super) use render::{Origin, image_markup};

pub(super) fn parse(text: &str) -> Option<Node> {
    let mut options = ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    ::markdown::to_mdast(text, &options).ok()
}

pub(super) const INDEX_LINKS: usize = 96;
const MAX_TITLE_BYTES: usize = 512;

#[derive(Default)]
pub(super) struct Outline {
    pub(super) plain: Vec<Range<usize>>,
    pub(super) chars: usize,
    pub(super) title: Option<String>,
    pub(super) headings: BTreeMap<usize, (usize, String)>,
    pub(super) checks: BTreeMap<usize, bool>,
    pub(super) mentions: BTreeSet<usize>,
    pub(super) links: Vec<String>,
    pub(super) partial: bool,
    pub(super) blocks: Vec<Block>,
    anchors: BTreeMap<String, Option<usize>>,
}

impl Outline {
    pub(super) fn mention_line(&self, title: &str) -> Option<usize> {
        self.blocks.iter().find_map(|block| {
            let found = block.tokens.iter().any(|(_, token)| match token {
                Token::Jump { target, .. } => {
                    target.split('#').next().map(str::trim) == Some(title)
                }
                _ => false,
            });
            found.then_some(block.line)
        })
    }
    fn anchor(&mut self, key: String, line: usize) {
        self.anchors
            .entry(key)
            .and_modify(|old| *old = None)
            .or_insert(Some(line));
    }
    pub(super) fn resolve(&self, key: &str) -> Option<usize> {
        self.anchors.get(key.trim()).copied().flatten()
    }
    pub(super) fn targets(&self) -> Vec<String> {
        self.anchors
            .iter()
            .filter(|(name, line)| line.is_some() && !name.starts_with(':'))
            .take(128)
            .map(|(k, _)| k.clone())
            .collect()
    }
}

pub(super) struct Block {
    pub(super) line: usize,
    pub(super) bytes: Range<usize>,
    tokens: Vec<(Range<usize>, Token)>,
    math: Option<String>,
    callout: Option<String>,
    heading: bool,
}
#[derive(Clone, Debug, Eq, PartialEq)]
enum Token {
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

pub(super) fn footnote(id: &str) -> String {
    id.parse::<usize>()
        .ok()
        .filter(|v| (1..=20).contains(v) && v.to_string() == id)
        .and_then(|n| char::from_u32(0x245f + n as u32))
        .map_or_else(|| format!("〔{id}〕"), |c| c.to_string())
}

pub(super) fn footnote_return(id: &str) -> String {
    format!("↑ {}", footnote(id))
}

pub(super) fn callout(raw: &str) -> Option<&str> {
    let (name, _) = raw
        .trim_start()
        .strip_prefix('>')?
        .trim_start()
        .strip_prefix("[!")?
        .split_once(']')?;
    (name.len() <= 30 && name.chars().all(|c| c.is_ascii_alphabetic() || c == '-')).then_some(name)
}

pub(super) fn paragraph_id(text: &str) -> Option<&str> {
    let last = text.split_whitespace().last()?;
    let key = last.strip_prefix('^')?;
    (!key.is_empty()
        && key.len() <= 96
        && key
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_')))
    .then_some(last)
}

fn tokens(line: &str) -> Vec<(Range<usize>, Token)> {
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

fn inspect(node: &Node, source: &str, model: &mut Outline, block: &mut Block) {
    let Some(p) = node.position() else { return };
    let offset = p.start.offset;
    let span = offset..p.end.offset;
    let Some(raw) = source.get(span.clone()) else {
        return;
    };
    let line = p.start.line - 1;
    match node {
        Node::Heading(h) => {
            let label = node.to_string();
            model
                .headings
                .insert(line, (usize::from(h.depth), label.clone()));
            model.anchor(label, block.line);
        }
        Node::ListItem(item) => {
            if let Some(value) = item.checked {
                model.checks.insert(line, value);
            }
        }
        Node::Math(eq) => block.math = Some(eq.value.clone()),
        Node::InlineMath(eq) => block.tokens.push((span, Token::Math(eq.value.clone()))),
        Node::Link(l) => {
            let dest = l.url.as_str();
            let (name, frag) = dest.split_once('#').unwrap_or((dest, ""));
            if dest.starts_with('#') || name.ends_with(".md") && !name.contains(['/', ':', '\\']) {
                let target = format!(
                    "{}{}{}",
                    name.trim_end_matches(".md"),
                    if frag.is_empty() { "" } else { "#" },
                    frag
                );
                block.tokens.push((
                    span,
                    Token::Jump {
                        target,
                        label: node.to_string(),
                        embed: false,
                    },
                ));
            }
            return;
        }
        Node::LinkReference(_) | Node::ImageReference(_) => return,
        Node::Image(img) => {
            if !img.url.starts_with("data:image/png;base64,") {
                let label = if img.alt.is_empty() {
                    "图片"
                } else {
                    &img.alt
                };
                block.tokens.push((
                    span,
                    Token::Literal(format!("〔{label} · 未加载外部图片〕")),
                ));
            }
        }
        Node::FootnoteReference(note) => {
            model
                .anchors
                .entry(format!(":ref:{}", note.identifier))
                .or_insert(Some(block.line));
            block.tokens.push((
                span,
                Token::Jump {
                    target: format!("#:note:{}", note.identifier),
                    label: footnote(&note.identifier),
                    embed: false,
                },
            ));
        }
        Node::FootnoteDefinition(note) => {
            model.anchor(format!(":note:{}", note.identifier), block.line);
            if let Some((prefix, _)) = raw.split_once("]:") {
                block.tokens.push((
                    offset..offset + prefix.len() + 2,
                    Token::Jump {
                        target: format!("#:ref:{}", note.identifier),
                        label: footnote_return(&note.identifier),
                        embed: false,
                    },
                ));
            }
        }
        Node::Text(_) => {
            let mut base = offset;
            for (n, part) in raw.split_inclusive('\n').enumerate() {
                for (range, token) in tokens(part) {
                    if let Token::Jump { target, .. } = &token {
                        let name = target.split('#').next().unwrap_or_default().trim();
                        if !name.is_empty() {
                            if name.len() > MAX_TITLE_BYTES
                                || (model.links.len() >= INDEX_LINKS
                                    && !model.links.iter().any(|s| s == name))
                            {
                                model.partial = true;
                                continue;
                            }
                            model.mentions.insert(line + n);
                            if !model.links.iter().any(|s| s == name) {
                                model.links.push(name.to_owned());
                            }
                        }
                    }
                    block
                        .tokens
                        .push((base + range.start..base + range.end, token));
                }
                base += part.len();
            }
        }
        _ => {}
    }
    if let Some(children) = node.children() {
        for child in children {
            inspect(child, source, model, block);
        }
        if matches!(node, Node::Paragraph(_))
            && matches!(children.last(), Some(Node::Text(_)))
            && let Some(id) = paragraph_id(raw)
        {
            let end = offset + raw.trim_end().len();
            model.anchor(id.to_owned(), block.line);
            // Only remove a recognised trailing block marker from the presentation.
            block
                .tokens
                .push((end - id.len()..end, Token::Literal(String::new())));
        }
    }
}

// Mirror the inventory label only for explicitly read, current Markdown.
// The service can omit labels after its size/count budget.
fn markdown_label(text: &str) -> Option<String> {
    let first = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let title: String = first
        .trim_start_matches('#')
        .trim_start()
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    (!title.is_empty()).then_some(title)
}

pub(super) fn outline_of(text: &str, markdown: bool) -> Outline {
    let mut model = Outline {
        chars: text.chars().count(),
        title: markdown.then(|| markdown_label(text)).flatten(),
        ..Default::default()
    };
    let Some(Node::Root(root)) = markdown.then(|| parse(text)).flatten() else {
        // Byte offsets let the virtual reader render a distant plain line in constant time.
        model.plain = text
            .lines()
            .map(|line| {
                let at = line.as_ptr() as usize - text.as_ptr() as usize;
                at..at + line.len()
            })
            .collect();
        return model;
    };
    for node in root.children {
        let Some(pos) = node.position() else { continue };
        let start = text[..pos.start.offset].rfind('\n').map_or(0, |i| i + 1);
        let bytes = start..pos.end.offset;
        let raw = &text[bytes.clone()];
        let mut block = Block {
            line: pos.start.line - 1,
            bytes,
            tokens: Vec::new(),
            math: None,
            callout: None,
            heading: matches!(node, Node::Heading(_)),
        };
        if matches!(&node, Node::Blockquote(_)) {
            block.callout = callout(raw).map(str::to_owned);
        }
        inspect(&node, text, &mut model, &mut block);
        model.blocks.push(block);
    }
    model
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn footnote_labels_keep_the_reference_and_definition_distinct() {
        let o = outline_of("第一处[^1]\n\n又一处[^1]\n\n[^1]: 来源", true);
        assert_eq!(o.resolve(":ref:1"), Some(0));
        assert_eq!(o.resolve(":note:1"), Some(4));
        assert_eq!(footnote("1"), "①");
        assert_eq!(footnote_return("1"), "↑ ①");
        assert_eq!(footnote_return("资料"), "↑ 〔资料〕");
    }
    #[test]
    fn exact_target_or_no_jump() {
        let o = outline_of(
            "标题\n===\n\n### 重复\n\n> ### 重复\n\n记录 ^会场\n\n[[放映#^票|别名]]\n\n`[[跳过]]`",
            true,
        );
        assert_eq!(o.resolve("标题"), Some(0));
        assert_eq!(o.resolve("重复"), None);
        assert_eq!(o.resolve("^会场"), Some(7));
        assert_eq!(o.links, ["放映"]);
    }
    #[test]
    fn blocks_preserve_crlf_list_table_math_and_fence_positions() {
        let s = "\r\n# 标题\r\n\r\n * 缩进\r\n   * 嵌套\r\n\r\n|字段|值|\n|---|---|\n|大小|1|\n\n~~~md\n[[不是链接]]\n~~~\n\n$$\na + b\n$$";
        let o = outline_of(s, true);
        assert_eq!(
            o.blocks.iter().map(|b| b.line).collect::<Vec<_>>(),
            [1, 3, 6, 10, 14]
        );
        assert_eq!(o.blocks[4].math.as_deref(), Some("a + b"));
        assert!(o.links.is_empty());
    }
}
