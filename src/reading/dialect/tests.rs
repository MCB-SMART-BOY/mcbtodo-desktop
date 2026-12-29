use super::super::{display_source, markdown, stream_source, written_source};
use gpui_kit::base::text::editor_host::{BlockNode, parse_markdown};
use std::{borrow::Cow, sync::Arc};

#[test]
fn journal_tokens_land_in_searchable_text_runs_not_links_or_inline_widgets() {
    let source = "先核对==片尾字幕==，参考[[映后交流#音轨|试音记录]]。\n\n> [!TIP] 放映前\n> ![[放映清单附件]]";
    let shown = written_source(source);
    assert_eq!(shown, display_source(source));
    assert_eq!(written_source(&shown), shown);
    let blocks = parse_markdown(&shown, Arc::new(markdown())).unwrap();
    let [
        BlockNode::Paragraph(p),
        BlockNode::Blockquote { children, .. },
    ] = blocks.as_slice()
    else {
        panic!("expected a paragraph and a quote")
    };
    let visible: String = p.children().iter().map(|run| run.text()).collect();
    assert_eq!(visible, "先核对片尾字幕，参考试音记录。");
    let at = visible.find("试音记录").unwrap();
    assert_eq!(&visible[at..at + "试音记录".len()], "试音记录");
    let [BlockNode::Paragraph(tip)] = children.as_slice() else {
        panic!("expected a quoted paragraph")
    };
    assert_eq!(
        tip.children()
            .iter()
            .map(|run| run.text())
            .collect::<String>(),
        "提示 放映前\n放映清单附件"
    );
    let mut bold = false;
    for run in p.children().iter().chain(tip.children()) {
        assert!(run.as_custom().is_none() && run.as_image().is_none());
        for (span, mark) in run.mark_runs() {
            assert!(mark.link.is_none());
            bold |= mark.bold && &run.text()[span.clone()] == "片尾字幕";
        }
    }
    assert!(bold);
    assert!(source.contains("[[映后交流#音轨|试音记录]]"));
}

#[test]
fn literals_and_existing_links_are_not_reinterpreted_as_journal_tokens() {
    for raw in [
        r"\==值==",
        r"\[[记录|别名]]",
        r"\![[附件]]",
        r"\> [!TIP] 原文",
        "`==值== [[记录|别名]]`",
        "    [[记录|别名]]",
        "```md\n> [!TIP] 原文\n==值== [[记录|别名]]\n```",
        "~~~md\n==值== [[记录|别名]]",
        "$x==y==z$",
        "[==值==](https://example.org/==值==)",
        "[[链接|标签]](file:///missing)",
        "![==标签==](file:///missing)",
        "> [!TIP](file:///missing)",
        "[id]: https://example.org/==值==",
        "a == b && c == d",
        "x === y === z",
        "==未完",
        "[[电影|未完",
        "[[记录|/done]]",
    ] {
        assert_eq!(written_source(raw), raw, "{raw}");
        assert_eq!(display_source(raw), raw, "{raw}");
    }
}

#[test]
fn only_closed_dialect_is_projected_during_streaming() {
    let partial = "先看[[记录|别";
    assert!(matches!(stream_source(partial), Cow::Borrowed(_)));
    let completed = format!("{partial}名]]");
    assert_eq!(stream_source(&completed), "先看别名");
    assert_eq!(stream_source(&completed), display_source(&completed));
    assert!(matches!(
        stream_source("```rs\nif a==b && c==d {\n"),
        Cow::Borrowed(_)
    ));
    for code in [
        "```md\n==样本== [[笔记]]\n```",
        "~~~rs\nif a==b && c==d { return }",
        "解释 `==样本== [[笔记]]`",
        "if a==b && c==d {",
        "标题\n========",
    ] {
        assert!(!super::streaming_candidate(code), "{code}");
    }
    assert_eq!(
        stream_source("`==原文==` 与 ==标记=="),
        "`==原文==` 与 **标记**"
    );
    assert_eq!(
        written_source("> [!WARNING] 留意\r\n再看==标记=="),
        "> **注意** 留意\r\n\r\n再看**标记**"
    );
}

#[test]
fn existing_quotes_tables_references_and_literal_comparisons_survive() {
    for source in [
        "> 放映前\n> 调音",
        "if left==right && prev==next { ok() }",
        "assert!(pick==a || pick==b);",
        "==1==2",
        "x==y==z",
        "a===b===c",
        "| 操作 | 说明 |\n|:---|---:|\n| `a==b && c==d` | [[不完整 |",
        "说明[^字幕]\n\n[^字幕]: 原文和 `==样本==`。",
        "[^页]: > [!TIP] 原始引用",
        "标题\n======\n\n正文\n---",
        "> [!TIP](file:///missing)\n> 仍是普通引用",
        "原样 [==标题==][来源]\n\n[来源]: https://example.org/[[a]]",
    ] {
        assert_eq!(display_source(source), source, "{source}");
    }
    assert_eq!(
        display_source("| 操作 | 说明 |\n|:---|---:|\n| ==字幕== | `a==b` |"),
        "| 操作 | 说明 |\n|:---|---:|\n| **字幕** | `a==b` |"
    );
}
