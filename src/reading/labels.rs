//! Short user-authored labels. The row owns its color, selection, hit area and accessible name.
use ::markdown::mdast::Node;
use gpui_kit::{
    FontStyle, FontWeight, HighlightStyle, StrikethroughStyle, StyledText, UnderlineStyle, px, rgb,
};
use std::ops::Range;

#[derive(Default)]
struct Label {
    text: String,
    spans: Vec<(Range<usize>, HighlightStyle)>,
}

impl Label {
    fn surround(mut self, prefix: &str, suffix: &str) -> Self {
        if !prefix.is_empty() {
            for (r, _) in &mut self.spans {
                r.start += prefix.len();
                r.end += prefix.len();
            }
            self.text.insert_str(0, prefix);
        }
        self.text.push_str(suffix);
        self
    }
    fn append(&mut self, value: &str, style: HighlightStyle) {
        let offset = self.text.len();
        self.text.push_str(value);
        if !value.is_empty() && style != HighlightStyle::default() {
            self.spans.push((offset..self.text.len(), style));
        }
    }

    // Carry the style down to each leaf. Nested marks must never cause
    // overlapping ranges or apply Markdown byte offsets to the visible text.
    fn collect(&mut self, node: &Node, mut style: HighlightStyle) -> Option<()> {
        match node {
            Node::Paragraph(_) => {}
            Node::Heading(_) | Node::Strong(_) => style.font_weight = Some(FontWeight::SEMIBOLD),
            Node::Emphasis(_) => style.font_style = Some(FontStyle::Italic),
            Node::Delete(_) => {
                style.strikethrough = Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                })
            }
            Node::Link(link) if !link.children.is_empty() => {
                style.underline = Some(UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                });
            }
            Node::InlineCode(code) => {
                style.background_color = Some(rgb(super::colors().border).opacity(0.5).into());
                self.append(&code.value, style);
            }
            Node::InlineMath(math) => {
                style.font_style = Some(FontStyle::Italic);
                self.append(&math.value, style);
            }
            Node::Image(image) if !image.alt.trim().is_empty() => self.append(&image.alt, style),
            Node::Text(text) => self.append(&text.value, style),
            // A title is not a document. Never throw away a leading number,
            // a divider, a raw tag or a second block just to make it fit.
            _ => return None,
        }
        if let Some(children) = node.children() {
            for child in children {
                self.collect(child, style)?;
            }
        }
        Some(())
    }
}

fn marked(text: &str) -> Option<Label> {
    if text.len() > 4096
        || text.contains(['\r', '\n'])
        || !text.contains(['*', '_', '~', '`', '[', '#', '\\', '$', '&'])
    {
        return None;
    }
    let Node::Root(doc) = super::parse(text)? else {
        return None;
    };
    let [block] = doc.children.as_slice() else {
        return None;
    };
    let mut label = Label::default();
    label.collect(block, HighlightStyle::default())?;
    if label.text.trim().is_empty() || label.text.chars().any(char::is_control) {
        return None;
    }
    Some(label)
}

fn project(text: &str) -> Label {
    marked(text).unwrap_or_else(|| Label {
        text: text.to_owned(),
        ..Default::default()
    })
}

/// Inert spans keep the parent row's one click target and truncation rules.
pub(crate) fn inline(text: &str) -> StyledText {
    decorated("", text, "")
}

/// Keep row numbers, actors, counts and timestamps outside the grammar.
pub(crate) fn decorated(prefix: &str, text: &str, suffix: &str) -> StyledText {
    let label = project(text).surround(prefix, suffix);
    StyledText::new(label.text).with_highlights(label.spans)
}

/// Visible title for width measurements or a plain OS notification.
pub(crate) fn plain(text: &str) -> String {
    project(text).text
}

/// A pending message can be many paragraphs long. Its compact control
/// reserves one line only. The expanded editor owns the unmodified bytes.
pub(crate) fn preview(text: &str) -> String {
    let mut lines = text
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(first) = lines.next() else {
        return String::new();
    };
    let mut label = if first.starts_with("~~~") || first.starts_with("```") {
        "代码块".to_owned()
    } else {
        let item = first
            .strip_prefix(['-', '*', '+'])
            .and_then(|s| s.strip_prefix(' '));
        if let Some(s) = item {
            if let Some(body) = s.strip_prefix("[ ] ") {
                format!("☐ {}", plain(body))
            } else if let Some(body) = s.strip_prefix("[x] ").or_else(|| s.strip_prefix("[X] ")) {
                format!("☑ {}", plain(body))
            } else {
                format!("• {}", plain(s))
            }
        } else if let Some((prefix, rest)) = first.split_once(' ')
            && let Some(number) = prefix.strip_suffix(['.', ')'])
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
        {
            format!("{prefix} {}", plain(rest))
        } else {
            plain(first)
        }
    };
    if lines.next().is_some() {
        label.push('…');
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_draft_preview_never_spills_into_other_controls() {
        assert_eq!(
            preview("\r\n**核对片尾**\n- [ ] 原声\n- [ ] 字幕"),
            "核对片尾…"
        );
        assert_eq!(preview("- [X] 已看 **正片**\r\n下一行"), "☑ 已看 正片…");
        assert_eq!(preview("- [ ] [预告](file:///a)"), "☐ 预告");
        assert_eq!(preview("42. 提前 **240** 毫秒"), "42. 提前 240 毫秒");
        assert_eq!(preview("~~~rust\nlet x = 1;\n~~~"), "代码块…");
        assert_eq!(preview("a_b_c"), "a_b_c");
    }

    #[test]
    fn punctuation_outside_the_title_stays_literal() {
        let title = project("核对**字幕**").surround("第 1. ", "   ·  #1_2_");
        assert_eq!(title.text, "第 1. 核对字幕   ·  #1_2_");
        assert_eq!(&title.text[title.spans[0].0.clone()], "字幕");
    }

    #[test]
    fn inline_runs_follow_displayed_utf8_bytes_and_keep_nested_marks() {
        let label = project("完成 **第 42 条 *字幕***，核对 `00:08` 和 ~~旧版~~ 🐋");
        assert_eq!(label.text, "完成 第 42 条 字幕，核对 00:08 和 旧版 🐋");
        assert!(
            label
                .spans
                .iter()
                .all(|(r, _)| label.text.get(r.clone()).is_some())
        );
        assert!(label.spans.windows(2).all(|w| w[0].0.end <= w[1].0.start));
        let style = |word| {
            label
                .spans
                .iter()
                .find(|(r, _)| &label.text[r.clone()] == word)
                .unwrap()
                .1
        };
        assert!(style("字幕").font_style.is_some());
        assert!(style("字幕").font_weight.is_some());
        assert!(style("旧版").strikethrough.is_some());
        assert!(style("00:08").background_color.is_some());
    }

    #[test]
    fn labels_hide_markup_without_reinterpreting_ids_or_emptying_the_row() {
        assert_eq!(plain("### 核对 **字幕**"), "核对 字幕");
        assert_eq!(plain("按 [规范](https://example.invalid) 改"), "按 规范 改");
        assert_eq!(plain(r"\*\*字面\*\*"), "**字面**");
        for s in [
            "",
            "C++_guides_02",
            "#42",
            "***",
            "x < y",
            "1. 会议",
            "**还没写完",
            "[](/path)",
            "# **多行**\n正文",
            "----",
            "[[标题#^段落]]",
            "a_b_c",
            "1 + 2 > 1",
        ] {
            assert_eq!(plain(s), s);
        }
    }
}
