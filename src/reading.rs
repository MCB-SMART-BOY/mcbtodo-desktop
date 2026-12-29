//! Read-only Markdown for user content. Presentation never supplies a write,
//! selects an attachment, opens a URL, or replaces the original on the clipboard.
use crate::appearance::{Colors, DARK, colors};
use gpui_kit::{
    App, Div, IntoElement, ParentElement as _, SharedString, Window,
    base::text::{MarkdownParseContext, MarkdownPlugin},
    div,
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
use std::{borrow::Cow, sync::Arc};

pub(crate) mod dialect;
pub(crate) mod formula;
mod highlight;
mod labels;
pub(crate) use labels::{decorated, inline, plain, preview};

pub(crate) fn parse(text: &str) -> Option<::markdown::mdast::Node> {
    // Labels and live drafts can contain arbitrary pasted Markdown. Fall
    // back to the source on a parser failure, just like the GPUI reader.
    let root = std::panic::catch_unwind(|| {
        let mut options = ::markdown::ParseOptions::gfm();
        options.constructs.math_text = true;
        options.constructs.math_flow = true;
        ::markdown::to_mdast(text, &options)
    })
    .ok()?
    .ok()?;
    let mut stack = vec![(&root, 0)];
    while let Some((node, depth)) = stack.pop() {
        if let Some(children) = node.children() {
            if depth >= 32 {
                // Drop an excessively deep tree iteratively as well.
                let mut nodes = vec![root];
                while let Some(mut node) = nodes.pop() {
                    if let Some(children) = node.children_mut() {
                        nodes.append(children);
                    }
                }
                return None;
            }
            stack.extend(children.iter().map(|child| (child, depth + 1)));
        }
    }
    Some(root)
}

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

pub(super) fn markdown() -> MarkdownExtensions {
    MarkdownExtensions::default()
        .raw_html(false)
        .plugin(Equation(true))
        .plugin(Equation(false))
}

// GPUI reflows a Markdown soft break between CJK characters to zero
// width. Locate literal prose breaks with the same parser, before that
// normalization. Never append spaces to code, table rows or list syntax.
pub(crate) fn display_source(source: &str) -> String {
    normalize(source, false)
}

/// Chat's quote command prefixes every quoted line. A question directly
/// underneath belongs to the writer, even when CommonMark would extend the
/// preceding quotation with a lazy continuation. Only transform prose breaks;
/// code, raw history, copies and the outbound string retain their exact bytes.
pub(crate) fn written_source(source: &str) -> String {
    normalize(source, true)
}

#[derive(Clone, Copy)]
enum Context {
    Body,
    Quote,
    List,
}

// Only text nodes may contain soft breaks. The renderer has bounded AST depth.
// Each continuation is interpreted relative to the original paragraph, never
// by scanning arbitrary lines inside fences, inline code, tables or math.
fn prose_breaks(
    node: &Node,
    cx: &MarkdownParseContext<'_>,
    mut context: Context,
    writing: bool,
    breaks: &mut dialect::Edits,
) {
    match node {
        Node::Blockquote(_) if writing => context = Context::Quote,
        // A journal callout has a title line. Keep it separate from the
        // first body line even in a reply, without changing other quotes.
        Node::Blockquote(_) if dialect::alert(node, cx).is_some() => {}
        Node::List(_) | Node::ListItem(_) if writing => {
            if !matches!(context, Context::Quote) {
                context = Context::List;
            }
        }
        Node::Paragraph(p) => {
            for child in &p.children {
                let Node::Text(text) = child else { continue };
                let (Some(pos), Some(raw)) = (&text.position, cx.node_source(child)) else {
                    continue;
                };
                for (i, ch) in raw.match_indices(['\r', '\n']) {
                    if ch == "\n" && raw[..i].ends_with('\r') {
                        continue;
                    }
                    let at = pos.start.offset + i;
                    let Some(suffix) = cx.source().get(at + 1..) else {
                        continue;
                    };
                    let line = suffix
                        .strip_prefix('\n')
                        .filter(|_| ch == "\r")
                        .unwrap_or(suffix);
                    let leave = match context {
                        Context::Quote => !line.trim_start_matches([' ', '\t']).starts_with('>'),
                        Context::List => !line.starts_with([' ', '\t']),
                        Context::Body => false,
                    };
                    let extra = if !leave {
                        "  "
                    } else if ch == "\r" && suffix.starts_with('\n') {
                        "\r\n"
                    } else if ch == "\r" {
                        "\r"
                    } else {
                        "\n"
                    };
                    breaks.push((at..at, extra.into()));
                    if leave {
                        context = Context::Body;
                    }
                }
            }
            return;
        }
        _ => return,
    }
    for child in node.children().into_iter().flatten() {
        prose_breaks(child, cx, context, writing, breaks);
    }
}

fn normalize(source: &str, writing: bool) -> String {
    project(source, Some(writing), dialect::possible(source)).into_owned()
}

/// Preserve the incremental parser's input until a journal token closes.
/// The normal settlement pass restores any soft paragraph breaks.
pub(crate) fn stream_source(source: &str) -> Cow<'_, str> {
    project(source, None, dialect::streaming_candidate(source))
}

fn project(source: &str, writing: Option<bool>, journal: bool) -> Cow<'_, str> {
    let breaks = writing.is_some() && source.contains(['\n', '\r']);
    if !breaks && !journal {
        return Cow::Borrowed(source);
    }
    let probe = markdown().block_parser(move |node, cx| {
        let mut edits = dialect::Edits::new();
        if breaks {
            prose_breaks(node, cx, Context::Body, writing == Some(true), &mut edits);
        }
        if journal {
            dialect::collect(node, cx, &mut edits);
            edits.sort_unstable_by_key(|(range, _)| range.start);
        }
        Some(MarkdownNode::new("reading-edits", edits))
    });
    let Ok(blocks) = parse_markdown(source, Arc::new(probe)) else {
        return Cow::Borrowed(source);
    };
    let mut display = String::new();
    let mut start = 0;
    for block in blocks {
        if let BlockNode::Custom { node, .. } = block
            && let Some(edits) = node.data::<dialect::Edits>()
        {
            for (span, value) in edits {
                let Some(prefix) = source.get(start..span.start) else {
                    return Cow::Borrowed(source);
                };
                display.push_str(prefix);
                display.push_str(value);
                start = span.end;
            }
        }
    }
    if start == 0 {
        return Cow::Borrowed(source);
    }
    display.push_str(&source[start..]);
    Cow::Owned(display)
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

/// Single-line labels use inert runs. Prose can be selected but never opens
/// links or loads external images. Keep ordinary short strings inexpensive.
fn prose(id: impl Into<ElementId>, text: &str, size: f32, leading: f32, writing: bool) -> Div {
    let surface = div()
        .min_w_0()
        .w_full()
        .whitespace_normal()
        .text_size(px(size))
        .line_height(px(leading));
    if !has_markup(text) {
        return surface.child(text.to_owned());
    }
    surface.child(
        prepared(id, normalize(text, writing).into())
            .text_size(px(size))
            .line_height(px(leading)),
    )
}

pub(crate) fn has_markup(text: &str) -> bool {
    if text.match_indices("==").nth(1).is_some()
        || text.contains([
            '\n', '\r', '*', '_', '`', '#', '~', '[', '\\', '>', '<', '$', '&',
        ])
    {
        return true;
    }
    let line = text.trim_start();
    let suffix = line.trim_start_matches(|c: char| c.is_ascii_digit());
    ["- ", "+ ", "---", "-\t", "+\t"]
        .iter()
        .any(|s| line.starts_with(s))
        || (suffix.len() < line.len() && (suffix.starts_with(". ") || suffix.starts_with(") ")))
}

pub(crate) fn body(id: impl Into<ElementId>, text: &str) -> Div {
    prose(id, text, 14., 24., false)
}

pub(crate) fn written(id: impl Into<ElementId>, text: &str) -> Div {
    prose(id, text, 14., 24., true)
}

pub(crate) fn compact(id: impl Into<ElementId>, text: &str) -> Div {
    prose(id, text, 13., 21., false)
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

    #[test]
    fn leaving_a_checklist_in_the_editor_leaves_it_in_the_message() {
        for eol in ["\n", "\r\n", "\r"] {
            let message = ["- [ ] 试音", "- [x] 再听一遍", "你好", "已收到"].join(eol);
            let view = written_source(&message);
            assert_eq!(
                view,
                format!("- [ ] 试音{eol}- [x] 再听一遍{eol}{eol}你好  {eol}已收到")
            );
            let blocks = parse_markdown(&view, Arc::new(markdown())).unwrap();
            assert!(matches!(
                blocks.as_slice(),
                [BlockNode::List { .. }, BlockNode::Paragraph(_)]
            ));
            assert_eq!(written_source(&view), view);
        }
        assert_eq!(
            written_source("1. 工作\n   细节\n2. 后续"),
            "1. 工作  \n   细节\n2. 后续"
        );
        assert_eq!(
            written_source("- 甲\n  - 乙\n  - 丙"),
            "- 甲\n  - 乙\n  - 丙"
        );
        assert_eq!(
            written_source("- 甲\n  ~~~\n  乙\n  丙\n  ~~~"),
            "- 甲\n  ~~~\n  乙\n  丙\n  ~~~"
        );
    }

    #[test]
    fn deeply_nested_labels_fall_back_to_literal_text() {
        let text = format!("{}原文", "> ".repeat(96));
        assert!(super::parse(&text).is_none());
    }

    #[test]
    fn a_written_question_can_follow_a_quote_without_becoming_part_of_the_quote() {
        for eol in ["\n", "\r\n"] {
            let quoted = ["> **核对**第 42 句", "> 原片为 24 帧", "要提前多少？"].join(eol);
            let formatted = written_source(&quoted);
            assert_eq!(
                formatted,
                format!("> **核对**第 42 句  {eol}> 原片为 24 帧{eol}{eol}要提前多少？")
            );
            assert_eq!(
                parse_markdown(&formatted, Arc::new(markdown()))
                    .unwrap()
                    .len(),
                2
            );
            assert_eq!(quoted.lines().count(), 3);
        }
        for literal in [
            "```text\n> **引用**\n下一行\n```",
            "> ```text\n> a\n> b\n> ```",
            "> 第一段\n\n第二段",
            "abc > 1",
            "`> 引用\n下一行`",
        ] {
            assert_eq!(written_source(literal), literal);
        }
    }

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
fn settle_breaks_without_mutating_the_original() {
    let source = "第一项\n第二项";
    let settled = display_source(source);
    assert_eq!(settled, "第一项  \n第二项");
    assert_eq!(source, "第一项\n第二项");
    assert_eq!(display_source("替换"), "替换");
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
