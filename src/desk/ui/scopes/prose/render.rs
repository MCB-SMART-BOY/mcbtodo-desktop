use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui_kit::{
    ImageCacheError, ImageSource, Overflow, SharedUri, StyleRefinement,
    base::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView, TextViewStyle},
};

const PNG: &str = "data:image/png;base64,";
pub(in crate::desk::ui::scopes) fn image_markup(bytes: &[u8]) -> Option<String> {
    valid_png(bytes).then(|| format!("![图片]({PNG}{})", STANDARD.encode(bytes)))
}

fn valid_png(bytes: &[u8]) -> bool {
    if bytes.len() < 33
        || bytes.len() > 192 * 1024
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
    {
        return false;
    }
    let dim = |index| u32::from_be_bytes(bytes[index..index + 4].try_into().unwrap());
    let (w, h) = (dim(16), dim(20));
    w > 0 && h > 0 && w.saturating_mul(h) <= 2_097_152
}

pub(in crate::desk::ui::scopes) fn image(uri: &SharedUri) -> ImageSource {
    if let Some(encoded) = uri.as_ref().strip_prefix(PNG)
        && encoded.len() <= 256 * 1024
        && let Ok(bytes) = STANDARD.decode(encoded)
        && valid_png(&bytes)
    {
        return Arc::new(gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Png,
            bytes,
        ))
        .into();
    }
    ImageSource::Custom(Arc::new(|_, _| {
        Some(Err(ImageCacheError::Asset("未加载图片".into())))
    }))
}

struct Inline;
impl MarkdownPlugin for Inline {
    fn name(&self) -> &str {
        "inline-note"
    }
    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Link(l) = node else {
            return None;
        };
        let value = node.to_string();
        let content = match l.url.as_str() {
            "#note-mark" => Token::Mark(value.clone()),
            "#note-tex" => Token::Math(value.clone()),
            _ => return None,
        };
        Some(MarkdownNode::new(self.name(), content).text(value))
    }
    fn render(&self, node: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        match node.data::<Token>() {
            Some(Token::Math(x)) => formula::render(x, false),
            _ => div()
                .rounded_sm()
                .px_1()
                .bg(rgb(colors().amber_fill))
                .text_color(rgb(colors().text))
                .child(node.as_text().to_owned()),
        }
    }
}
fn literal(value: &str) -> String {
    let mut text = String::new();
    for c in value.chars() {
        if c.is_ascii_punctuation() {
            text.push('\\');
        }
        text.push(c);
    }
    text
}

impl Block {
    fn prepare(&self, source: &str) -> (String, Vec<String>) {
        let mut links = Vec::new();
        let mut text = String::new();
        let mut cursor = self.bytes.start;
        for (span, t) in &self.tokens {
            let Some(prefix) = source.get(cursor..span.start) else {
                continue;
            };
            text.push_str(prefix);
            cursor = span.end;
            let value = match t {
                Token::Mark(v) => format!("[{}](#note-mark)", literal(v)),
                Token::Math(v) => format!("[{}](#note-tex)", literal(v)),
                Token::Literal(v) => literal(v),
                Token::Jump {
                    target,
                    label,
                    embed,
                } => {
                    let index = links.len();
                    links.push(target.clone());
                    let name = if *embed {
                        format!("附件 · {label}")
                    } else {
                        label.clone()
                    };
                    format!("[{}](#note-jump-{index})", literal(&name))
                }
            };
            text.push_str(&value);
        }
        if let Some(tail) = source.get(cursor..self.bytes.end) {
            text.push_str(tail);
        }
        if let Some(kind) = &self.callout {
            // We paint a single callout rather than nesting a quote within it.
            text = text
                .replacen(&format!("[!{kind}]"), "", 1)
                .split_inclusive('\n')
                .map(|line| {
                    line.trim_start_matches(' ')
                        .strip_prefix('>')
                        .unwrap_or(line)
                        .trim_start_matches(' ')
                })
                .collect();
            if let Some(last) = text
                .lines()
                .next()
                .map(str::len)
                .filter(|n| *n != 0 && *n < text.len())
            {
                text.insert_str(last, "  ");
            }
        }
        (text, links)
    }
}

pub(in crate::desk::ui::scopes) fn callout_style(kind: &str) -> (&str, u32, u32) {
    let c = colors();
    match kind.to_ascii_lowercase().as_str() {
        "tip" | "success" => ("提示", c.soft, c.subtle),
        "warning" | "caution" => ("注意", c.amber_fill, c.amber),
        "danger" | "error" => ("警告", c.error_fill, c.red),
        "note" | "info" => ("笔记", c.soft, c.subtle),
        _ => (kind, c.soft, c.subtle),
    }
}

pub(in crate::desk::ui::scopes) const BODY: f32 = 15.;
pub(in crate::desk::ui::scopes) const LEADING: f32 = 27.;
pub(in crate::desk::ui::scopes) const CODE: f32 = 13.;
pub(in crate::desk::ui::scopes) const CELL: f32 = 14.;
pub(in crate::desk::ui::scopes) fn heading(level: u8) -> f32 {
    match level {
        1 => 23.,
        2 => 20.,
        3 => 17.,
        4 => 16.,
        _ => BODY,
    }
}

fn style() -> TextViewStyle {
    let c = colors();
    let mut table = StyleRefinement::default().border_0().rounded_sm();
    table.overflow.x = Some(Overflow::Scroll);
    TextViewStyle::default()
        .with_dark(std::ptr::eq(c, &crate::appearance::DARK))
        .with_foreground(rgb(c.text).into())
        .with_muted_foreground(rgb(c.muted).into())
        .with_border(rgb(c.rule).into())
        .with_link(rgb(c.accent).into())
        .with_link_hover(rgb(c.accent).into())
        .with_selection(rgb(c.select).into())
        .with_code_background(rgb(c.field).into())
        .with_inline_code_style(
            StyleRefinement::default()
                .font_family("Maple Mono NF CN")
                .bg(rgb(c.field))
                .px(px(3.))
                .rounded_sm(),
        )
        .with_code_block(
            StyleRefinement::default()
                .font_family("Maple Mono NF CN")
                .text_size(px(CODE))
                .line_height(px(22.))
                .px(px(16.))
                .py(px(12.))
                .bg(rgb(c.field))
                .rounded_md(),
        )
        .with_heading(|level| {
            StyleRefinement::default()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(heading(level)))
                .line_height(px(heading(level) + 10.))
        })
        .with_table_head(
            StyleRefinement::default()
                .bg(rgb(c.soft))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(c.subtle)),
        )
        .with_table_cell(
            StyleRefinement::default()
                // GPUI draws column dividers in the cell border color.
                // Keep only its horizontal row rules, including on hover.
                .border_color(gpui_kit::rgba(0))
                .py(px(5.))
                .px(px(12.))
                .text_size(px(CELL))
                .line_height(px(23.)),
        )
        .with_table_row_hover(rgb(c.hover).into())
        .with_blockquote_style(
            StyleRefinement::default()
                .pl(px(12.))
                .border_l_2()
                .border_color(rgb(c.edge))
                .text_color(rgb(c.subtle)),
        )
        .with_table(table)
}

#[derive(Clone, Copy)]
pub(in crate::desk::ui::scopes) struct Origin {
    pub id: Id,
    pub revision: Id,
    pub edit: Option<Operation>,
}
impl Workbench {
    pub(in crate::desk::ui::scopes) fn prose_block(
        &self,
        block: &Block,
        source: &str,
        origin: Origin,
        cx: &mut Context<Self>,
    ) -> Div {
        let line = block.line;
        let Origin { id, revision, edit } = origin;
        let mut body = column().flex_none().w_full().py(px(6.));
        if block.heading {
            body = body.pt(px(18.)).pb(px(4.));
        }
        if let Some(math) = &block.math {
            return body.child(
                row()
                    .id(("equation", line))
                    .w_full()
                    .overflow_x_scroll()
                    .justify_center()
                    .py_2()
                    .child(formula::render(math, true)),
            );
        }
        let (mut text, links) = block.prepare(source);
        if let Some(kind) = &block.callout {
            let (label, bg, fg) = callout_style(kind);
            let mut title = None;
            if let Some((first, rest)) = text.split_once('\n') {
                let first = first.trim();
                if first.len() <= 64 && !first.contains(['[', '*', '_', '~', '\x60', '$']) {
                    if !first.is_empty() {
                        title = Some(first.to_owned());
                    }
                    // Keep line numbers for any task click in the remainder.
                    text = format!("\n{rest}");
                }
            }
            body = body
                .mt_1()
                .mb_1()
                .py(px(10.))
                .px(px(14.))
                .bg(rgb(bg))
                .rounded(px(7.))
                .gap(px(2.))
                .child(
                    row()
                        .gap(px(6.))
                        .child(crate::icons::icon_at(Icon::Info, fg, 15.))
                        .child(
                            caption(label)
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(fg)),
                        )
                        .children(title.map(|title| caption(title).text_color(rgb(colors().text)))),
                );
        }
        let owner = cx.weak_entity();
        let mut view = TextView::markdown(format!("note-{id}-{revision}-{line}"), text.clone())
            .markdown_raw_html(false)
            .plugin(Inline)
            .plugin(crate::desk::ui::chat::NoteFigure)
            .image_source(image)
            .style(style())
            .link(|link, _| {
                let target = link.url.as_str();
                (target.starts_with('#')
                    || target.starts_with("https://")
                    || target.starts_with("http://"))
                .then(|| link.clone())
            })
            .on_link_click(move |url, _, w, cx| {
                cx.stop_propagation();
                let _ = owner.update(cx, |a, cx| {
                    if a.room.editing() || a.source_text(id, revision).is_none() {
                        return;
                    }
                    if let Some(index) = url
                        .strip_prefix("#note-jump-")
                        .and_then(|i| i.parse::<usize>().ok())
                    {
                        if let Some(target) = links.get(index) {
                            a.follow_note(id, revision, target, w, cx);
                        }
                    } else if url.starts_with("https://") || url.starts_with("http://") {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(url.to_string()));
                        a.error = Some("已复制网页地址。请在浏览器核对后打开。".into());
                        cx.notify();
                    }
                });
            });
        if let Some(op) = edit {
            let owner = cx.weak_entity();
            view = view.on_task_toggle(move |task, w, cx| {
                cx.stop_propagation();
                let Some(prefix) = text.get(..task.marker_range().start) else {
                    return;
                };
                let index = line + prefix.matches('\n').count();
                let _ = owner.update(cx, |a, cx| {
                    a.toggle_note_check((op, id, revision), index, task.checked(), w, cx)
                });
            });
        }
        body.child(
            view.w_full()
                .min_w_0()
                .overflow_hidden()
                .text_size(px(BODY))
                .line_height(px(LEADING)),
        )
    }

    pub(in crate::desk::ui::scopes) fn journal_markdown(
        &self,
        text: &str,
        origin: Origin,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(index) = self.room.journal.markdown(origin.id) else {
            return div().child(text.to_owned());
        };
        column().flex_none().children(
            index
                .blocks
                .iter()
                .map(|block| self.prose_block(block, text, origin, cx)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_file_network_or_malformed_png_image_source() {
        for uri in [
            "file:///etc/hosts",
            "https://example.org/x.png",
            "data:image/svg+xml;base64,IA==",
            "data:image/png;base64,IA==",
        ] {
            assert!(matches!(
                image(&SharedUri::from(uri)),
                ImageSource::Custom(_)
            ));
        }
    }
    #[test]
    fn links_and_marks_skip_examples_and_images_preserve_alt() {
        let s = r"看[[海报#时间|开幕]]与 ==重点== 和 $E=mc^2$，![照片](file:///x)。
~~~md
[[none]]
~~~";
        let o = outline_of(s, true);
        let (v, targets) = o.blocks[0].prepare(s);
        assert_eq!(targets, ["海报#时间"]);
        assert!(
            v.contains("[开幕](#note-jump-0)")
                && v.contains("#note-mark")
                && v.contains("#note-tex")
                && v.contains("照片")
                && !v.contains("file:///")
        );
        assert!(o.blocks[1].prepare(s).1.is_empty());
    }

    #[test]
    fn a_block_id_is_hidden_only_in_presentation_and_double_targets_are_not_resolved() {
        let source = "导语\n\n正文 [[目标#音轨|回放]] ^落点\r\n\n~~~md\n例子 ^例\n~~~\n\n另页 ^乙\n\n另一段 ^乙";
        let index = outline_of(source, true);
        assert_eq!(index.resolve("^落点"), Some(2));
        assert_eq!(index.resolve("^例"), None);
        assert_eq!(index.resolve("^乙"), None);
        assert_eq!(index.mention_line("目标"), Some(2));
        assert!(!index.blocks[1].prepare(source).0.contains("^落点"));
        assert!(index.blocks[2].prepare(source).0.contains("^例"));
        assert!(source[index.blocks[1].bytes.clone()].ends_with("^落点"));
    }

    #[test]
    fn long_list_code_and_table_are_indivisible_at_arbitrary_line_boundaries() {
        let table = format!("|场次|座位|\n|---|---|\n{}", "|公映|12|\n".repeat(650));
        let list = "- [ ] 核验\n".repeat(651);
        let code = format!("~~~md\n{}~~~\n", "[[只作示范]]\n".repeat(701));
        let source = format!("{table}\n{list}\n{code}\n## 最后一场\n");
        let index = outline_of(&source, true);
        assert_eq!(index.blocks.len(), 4);
        assert_eq!(index.checks.len(), 651);
        assert!(index.links.is_empty());
        assert_eq!(index.resolve("最后一场"), Some(source.lines().count() - 1));
        for (expected, block) in [table, list, code].into_iter().zip(&index.blocks) {
            assert_eq!(block.prepare(&source).0.trim_end(), expected.trim_end());
        }
    }

    #[test]
    fn formulas_round_trip_through_inline_markup_and_code_is_literal() {
        use super::super::samples::{GUIDE, LOG};
        let guide = outline_of(GUIDE, true);
        assert_eq!(
            guide
                .blocks
                .iter()
                .filter_map(|b| b.math.as_deref())
                .collect::<Vec<_>>(),
            [r"\int_0^1 2x\,dx=1"]
        );
        let log = outline_of(LOG, true);
        assert_eq!(log.headings.len(), 4);
        for (text, model, expected) in [
            (GUIDE, &guide, vec![r"\lambda=2\pi/k"]),
            (LOG, &log, vec!["a_1=2", "a_2=4", "2^3", r"\frac{1}{"]),
        ] {
            let mut actual = Vec::new();
            for block in &model.blocks {
                let raw = &text[block.bytes.clone()];
                let prepared = block.prepare(text).0;
                if raw.starts_with("```") || raw.contains("`$x^2$`") {
                    assert_eq!(prepared, raw);
                    assert!(block.math.is_none());
                }
                if !prepared.contains("#note-tex") {
                    continue;
                }
                let parsed = super::super::parse(&prepared).unwrap();
                let mut stack = vec![&parsed];
                while let Some(node) = stack.pop() {
                    if matches!(node, Node::Link(l) if l.url == "#note-tex") {
                        actual.push(node.to_string());
                    }
                    if let Some(children) = node.children() {
                        stack.extend(children.iter().rev());
                    }
                }
                if raw.contains("晚潮未退") {
                    assert!(prepared.contains("晚潮未退"));
                }
            }
            assert_eq!(actual, expected);
            // Exercise the same offline TeX parser without constructing a window.
            for source in actual
                .iter()
                .map(String::as_str)
                .chain(model.blocks.iter().filter_map(|b| b.math.as_deref()))
            {
                let storage = pulldown_latex::Storage::new();
                let events = pulldown_latex::Parser::new(source, &storage).collect::<Vec<_>>();
                if source == r"\frac{1}{" {
                    assert!(events.iter().any(Result::is_err));
                    continue;
                }
                assert!(events.iter().all(Result::is_ok), "{source}");
                let mut xml = String::new();
                pulldown_latex::push_mathml(&mut xml, events.into_iter(), Default::default())
                    .unwrap();
                let doc = roxmltree::Document::parse(&xml).unwrap();
                assert!(!doc.descendants().any(|node| node.has_tag_name("merror")));
            }
        }
    }
}
