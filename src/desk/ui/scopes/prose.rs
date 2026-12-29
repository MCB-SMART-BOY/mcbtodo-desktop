//! One grammar for read mode, inline editing and the navigation index.
use super::*;
use ::markdown::{ParseOptions, mdast::Node};
use gpui_kit::{
    ImageCacheError, ImageSource,
    base::text::{TextView, TextViewStyle},
};
use std::{ops::Range, sync::Arc};

pub(super) fn parse(text: &str) -> Option<Node> {
    let mut options = ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    ::markdown::to_mdast(text, &options).ok()
}

/// Byte ranges partition the exact input. Keep indentation on the original
/// line, adjacent blank lines with the preceding block and whole GFM lists,
/// code, math and tables together.
pub(super) fn blocks(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    if let Some(Node::Root(root)) = parse(text) {
        for node in root.children.iter().skip(1) {
            if let Some(point) = node.position()
                && let Some(prefix) = text.get(..point.start.offset)
            {
                let end = prefix.rfind('\n').map_or(0, |i| i + 1);
                if end > start {
                    ranges.push(start..end);
                    start = end;
                }
            }
        }
    }
    ranges.push(start..text.len());
    ranges
}

impl Workbench {
    pub(super) fn live_block(&self, key: usize, text: &str, _cx: &mut Context<Self>) -> Div {
        let c = colors();
        column().flex_none().w_full().child(
            TextView::markdown(("prose", key), text.to_owned())
                .markdown_raw_html(false)
                .image_source(|_| {
                    ImageSource::Custom(Arc::new(|_, _| {
                        Some(Err(ImageCacheError::Asset("未加载外部图片".into())))
                    }))
                })
                .link(|_, _| None)
                .style(
                    TextViewStyle::default()
                        .with_foreground(rgb(c.text).into())
                        .with_border(rgb(c.border).into()),
                )
                .w_full()
                .min_w_0()
                .text_size(px(14.))
                .line_height(px(26.)),
        )
    }
}
#[test]
fn block_boundaries_preserve_original_bytes_and_structures() {
    let chunks = [
        "\r\n# 标题\r\n\r\n",
        " * 缩进\r\n   * 嵌套\r\n\r\n",
        "|字段|值|\n|---|---|\n|大小|1|\n\n",
        "~~~md\n[[不是链接]]\n~~~\n\n",
        "$$\na + b\n$$",
    ];
    let all = chunks.concat();
    assert_eq!(
        blocks(&all)
            .into_iter()
            .map(|r| &all[r])
            .collect::<Vec<_>>(),
        chunks
    );
    assert_eq!(blocks(""), [0..0]);
}
