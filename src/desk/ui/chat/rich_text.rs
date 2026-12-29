//! Selectable agent replies. The transcript and its copy action keep the source.
use crate::appearance::{Colors, DARK, colors};
use crate::desk::ui::scopes::prose::formula;
use gpui_kit::{
    App, IntoElement, SharedString, Window,
    base::text::{MarkdownParseContext, MarkdownPlugin},
};
use gpui_kit::{
    ElementId, FontWeight, ImageCacheError, ImageSource, Overflow, SharedUri, StyleRefinement,
    Styled as _,
    base::text::{
        MarkdownExtensions, MarkdownNode, TextView, TextViewStyle,
        editor_host::{BlockNode, parse_markdown},
        markdown_ast::Node,
    },
    px, rems, rgb,
};
use std::sync::Arc;

#[path = "transcript/highlight.rs"]
mod highlight;

struct Equation(bool);

impl MarkdownPlugin for Equation {
    fn is_block(&self) -> bool {
        self.0
    }
    fn name(&self) -> &str {
        if self.0 {
            "display-math"
        } else {
            "inline-math"
        }
    }
    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let value = match node {
            Node::Math(m) if self.0 => &m.value,
            Node::InlineMath(m) if !self.0 => &m.value,
            _ => return None,
        };
        if value.len() > 2048 || value.trim().is_empty() {
            return None;
        }
        let source = cx.node_source(node)?;
        Some(
            MarkdownNode::new(self.name(), value.clone())
                .text(source.to_owned())
                .markdown(source.to_owned()),
        )
    }
    fn render(&self, node: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        formula::render(
            node.data::<String>().map_or(node.as_text(), String::as_str),
            self.0,
        )
    }
}

/// Live chunks retain a stable prefix for GPUI's append parser. Only settled
/// answers need the CJK soft-break probe; comparing the full input also handles
/// rewrites at the service's history limit.
#[derive(Default)]
pub(super) struct Cache(std::collections::HashMap<usize, (SharedString, SharedString)>);
impl Cache {
    pub(super) fn prepare(&mut self, index: usize, text: &str, live: bool) -> SharedString {
        if live {
            return text.to_owned().into();
        }
        if let Some((source, display)) = self.0.get(&index)
            && source.as_ref() == text
        {
            return display.clone();
        }
        let raw: SharedString = text.to_owned().into();
        let display = if text.contains(['\n', '\r']) {
            SharedString::from(display_source(text))
        } else {
            raw.clone()
        };
        self.0.insert(index, (raw, display.clone()));
        display
    }
    pub(super) fn trim(&mut self, len: usize) {
        self.0.retain(|&i, _| i < len);
    }
}

pub(super) fn markdown() -> MarkdownExtensions {
    MarkdownExtensions::default()
        .raw_html(false)
        .plugin(Equation(true))
        .plugin(Equation(false))
}

// GPUI reflows a Markdown soft break between CJK characters to zero
// width. Locate literal prose breaks with the same parser, before that
// normalization. Never append spaces to code, table rows or list syntax.
fn display_source(source: &str) -> String {
    if !source.contains(['\n', '\r']) {
        return source.to_owned();
    }
    let probe = markdown().block_parser(|node, cx| {
        let mut breaks = Vec::new();
        if let Node::Paragraph(p) = node {
            for child in &p.children {
                if let Node::Text(text) = child
                    && let Some(pos) = &text.position
                    && let Some(raw) = cx.node_source(child)
                {
                    for (i, newline) in raw.match_indices(['\r', '\n']) {
                        if newline != "\n" || !raw[..i].ends_with('\r') {
                            breaks.push(pos.start.offset + i);
                        }
                    }
                }
            }
        }
        // Consume the whole top-level block in this probe. Nested paragraphs
        // (for example multi-line list entries) keep normal Markdown behavior.
        Some(MarkdownNode::new("reply-breaks", breaks))
    });
    let Ok(blocks) = parse_markdown(source, Arc::new(probe)) else {
        return source.to_owned();
    };
    let mut display = String::with_capacity(source.len());
    let mut start = 0;
    for block in blocks {
        if let BlockNode::Custom { node, .. } = block
            && let Some(breaks) = node.data::<Vec<usize>>()
        {
            for &at in breaks {
                let Some(prefix) = source.get(start..at) else {
                    return source.to_owned();
                };
                display.push_str(prefix);
                display.push_str("  ");
                start = at;
            }
        }
    }
    display.push_str(&source[start..]);
    display
}

// Agent text does not grant permission to fetch a URL or read a local file.
// A failed resolver lets GPUI show the image's alternative text immediately.
fn image_placeholder(_: &SharedUri) -> ImageSource {
    ImageSource::Custom(Arc::new(|_, _| {
        Some(Err(ImageCacheError::Asset("未加载外部图片".into())))
    }))
}

pub(super) fn style(palette: &Colors) -> TextViewStyle {
    // Very wide tables scroll within the bubble. Prose and code wrap normally.
    let mut table = StyleRefinement::default().bg(rgb(palette.bg)).rounded_md();
    table.overflow.x = Some(Overflow::Scroll);
    TextViewStyle::default()
        .with_dark(std::ptr::eq(palette, &DARK))
        .with_foreground(rgb(palette.text).into())
        .with_muted_foreground(rgb(palette.muted).into())
        .with_link(rgb(palette.accent).into())
        .with_border(rgb(palette.border).into())
        .with_selection(rgb(palette.accent).opacity(0.25).into())
        .with_paragraph_gap(rems(0.5))
        .with_heading(|level| {
            StyleRefinement::default()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(match level {
                    1 => 19.,
                    2 => 17.,
                    _ => 15.,
                }))
        })
        .with_code_background(rgb(palette.card).into())
        .with_code_block(
            StyleRefinement::default()
                .rounded_md()
                .font_family("Maple Mono NF CN")
                .text_size(px(13.)),
        )
        .with_inline_code_style(
            StyleRefinement::default()
                .font_family("Maple Mono NF CN")
                .text_size(px(14.))
                .bg(rgb(palette.card))
                .px(px(3.))
                .rounded_sm(),
        )
        .with_table(table)
}

pub(super) fn render(id: impl Into<ElementId>, text: &str) -> TextView {
    prepared(id, display_source(text).into())
}

pub(super) fn prepared(id: impl Into<ElementId>, text: SharedString) -> TextView {
    reader(TextView::markdown(id, text))
}

pub(super) fn reader(view: TextView) -> TextView {
    view.shared_code_block_highlighter(highlight::fences(std::ptr::eq(colors(), &DARK)))
        .markdown_extensions(markdown())
        .image_source(image_placeholder)
        .link(|_, _| None)
        .style(style(colors()))
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .text_size(px(14.))
        .line_height(px(26.6))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::LIGHT;

    fn parse(text: &str) -> Vec<BlockNode> {
        parse_markdown(&display_source(text), Arc::new(markdown())).unwrap()
    }

    #[test]
    fn pi_dependency_reply_preserves_all_four_lines() {
        let reply = "工作标题：把解释放回图例\n直接前置：画出书、作者与引文\n尚未满足：画出书、作者与引文\n实际解锁：给引用关系标方向";
        for source in [reply.to_owned(), reply.replace('\n', "\r\n")] {
            let blocks = parse(&source);
            let [BlockNode::Paragraph(p)] = blocks.as_slice() else {
                panic!("expected a single multiline paragraph")
            };
            let body: String = p.children().iter().map(|run| run.text()).collect();
            assert_eq!(body, reply);
        }
    }

    #[test]
    fn only_prose_soft_breaks_change_in_a_mixed_response() {
        let structures = "- 事项\n  说明\n- 第二项\n\n| 工作 | 时间 |\n| --- | --- |\n| 画图 | 09:00 |\n\n```sh\necho one\necho two\n```";
        let source = format!("**计划**\n下一行  \n已有换行\\\n`跨行\n代码`\n\n{structures}");
        assert_eq!(
            display_source(&source),
            source.replacen("**计划**\n", "**计划**  \n", 1)
        );
        let blocks = parse(&source);
        assert!(matches!(
            blocks.as_slice(),
            [
                BlockNode::Paragraph(_),
                BlockNode::List { .. },
                BlockNode::Table(_),
                BlockNode::CodeBlock(_)
            ]
        ));
    }

    #[test]
    fn chinese_reply_uses_inline_code_and_emphasis_without_delimiters() {
        let blocks = parse("当前工作目录 `/work` 是**空的**。");
        let [BlockNode::Paragraph(p)] = blocks.as_slice() else {
            panic!("expected one reply paragraph")
        };
        let body: String = p.children().iter().map(|run| run.text()).collect();
        assert_eq!(body, "当前工作目录 /work 是空的。");
        let marks = p.children().iter().flat_map(|run| {
            run.mark_runs()
                .iter()
                .map(|(range, mark)| (&run.text()[range.clone()], mark))
        });
        assert!(marks.clone().any(|(s, mark)| s == "/work" && mark.code));
        assert!(marks.into_iter().any(|(s, mark)| s == "空的" && mark.bold));
    }

    #[test]
    fn streaming_fence_keeps_code_literal_before_and_after_closing() {
        for closing in ["", "\n```"] {
            let blocks = parse(&format!("- 待办\n- 复盘\n\n```sh\necho '**ok**'{closing}"));
            let [BlockNode::List { children, .. }, BlockNode::CodeBlock(code)] = blocks.as_slice()
            else {
                panic!("expected a list and fenced block")
            };
            assert_eq!(children.len(), 2);
            assert_eq!(code.code().as_str(), "echo '**ok**'");
        }
    }

    #[test]
    fn replies_cannot_embed_html_or_request_image_resources() {
        let html = "<img src='file:///preview.png'>";
        let blocks = parse(html);
        let [BlockNode::Paragraph(p)] = blocks.as_slice() else {
            panic!("HTML should remain readable as text")
        };
        assert_eq!(
            p.children()
                .iter()
                .map(|run| run.text())
                .collect::<String>(),
            html
        );
        for url in [
            "https://example.org/icon",
            "file:///preview.png",
            "data:image/png;base64,x",
        ] {
            assert!(matches!(
                image_placeholder(&url.into()),
                ImageSource::Custom(_)
            ));
        }
    }

    #[test]
    fn code_and_text_follow_the_desktop_appearance() {
        for palette in [&LIGHT, &DARK] {
            let style = style(palette);
            assert_eq!(style.foreground(), rgb(palette.text).into());
            assert_eq!(style.code_background(), rgb(palette.card).into());
            assert_eq!(style.table().overflow.x, Some(Overflow::Scroll));
        }
    }
}

#[test]
fn settle_breaks_without_rewriting_a_stream_or_another_response() {
    let mut cache = Cache::default();
    let text = "第一项\n第二项";
    assert_eq!(cache.prepare(0, text, true).as_str(), text);
    assert!(cache.0.is_empty());
    let first = cache.prepare(0, text, false);
    assert_eq!(first.as_str(), "第一项  \n第二项");
    let longer = text.repeat(256);
    let saved = cache.prepare(0, &longer, false);
    let repeated = cache.prepare(0, &longer, false);
    assert_eq!(saved.as_str(), repeated.as_str());
    assert!(std::ptr::eq(
        saved.as_str().as_ptr(),
        repeated.as_str().as_ptr()
    ));
    assert_eq!(cache.prepare(0, "替换", false).as_str(), "替换");
    cache.trim(0);
    assert!(cache.0.is_empty());
}

#[test]
fn display_math_payload_preserves_source_and_is_not_an_image() {
    let source = r"$$
\frac{x}{2}
$$";
    let nodes = parse_markdown(source, Arc::new(markdown())).unwrap();
    let [BlockNode::Custom { node, .. }] = nodes.as_slice() else {
        panic!("formula block expected")
    };
    assert_eq!(node.as_markdown(), source);
    assert_eq!(node.data::<String>().unwrap(), r"\frac{x}{2}");
}
