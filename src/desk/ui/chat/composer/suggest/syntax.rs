//! Syntax suggestions are opt-in edits. Enter still submits / inserts a newline.
//! Inserting a matching delimiter never changes the bytes on either side.
use super::{Item, input};

const FENCES: &[(&str, &str)] = &[
    ("rust", "Rust"),
    ("python", "Python"),
    ("javascript", "JavaScript"),
    ("typescript", "TypeScript"),
    ("bash", "Shell"),
    ("json", "JSON"),
    ("sql", "SQL"),
    ("diff", "差异"),
    ("mermaid", "流程图"),
    ("markdown", "Markdown"),
    ("text", "纯文本"),
    ("yaml", "YAML"),
    ("toml", "TOML"),
    ("html", "HTML"),
    ("css", "CSS"),
    ("c", "C"),
    ("cpp", "C++"),
    ("java", "Java"),
    ("go", "Go"),
    ("kotlin", "Kotlin"),
    ("swift", "Swift"),
    ("latex", "LaTeX"),
    ("xml", "XML"),
    ("ruby", "Ruby"),
    ("zig", "Zig"),
];

fn fences(text: &str, cursor: usize, line: &str, mark: &str) -> Vec<Item> {
    let q = line[mark.len()..].trim_start().to_ascii_lowercase();
    let query = match q.as_str() {
        "rs" => "rust",
        "py" => "python",
        "js" => "javascript",
        "ts" => "typescript",
        "sh" => "bash",
        "md" => "markdown",
        "yml" => "yaml",
        "c++" => "cpp",
        _ => q.as_str(),
    };
    let rest = &text[cursor..];
    if !rest.is_empty() && !rest.starts_with(['\r', '\n']) {
        return vec![];
    }
    let start = cursor - line.len();
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let existing = rest.lines().any(|l| l.trim() == mark);
    let mut out = vec![];
    for &(id, name) in FENCES {
        if !id.starts_with(query) && !name.to_ascii_lowercase().starts_with(query) {
            continue;
        }
        let mut value = format!("{mark}{id}");
        let mut caret = value.len();
        if !existing {
            value.push_str(newline);
            caret = value.len();
            value.push_str(newline);
            value.push_str(mark);
        } else if value == line {
            continue;
        }
        out.push(Item::edit(
            name,
            if existing {
                "代码块语言"
            } else {
                "插入代码块"
            },
            start..cursor,
            value,
            caret,
        ));
    }
    out
}

pub(super) fn suggestions(text: &str, cursor: usize) -> Vec<Item> {
    let Some(prefix) = text.get(..cursor) else {
        return Vec::new();
    };
    let (before, line) = prefix.rsplit_once('\n').unwrap_or(("", prefix));
    let clean = line.trim_start_matches(' ');
    if (clean.starts_with("```") || clean.starts_with("~~~"))
        && line.len() - clean.len() <= 3
        && !input::in_block(before)
    {
        return fences(text, cursor, clean, &clean[..3]);
    }
    let tail = &text[cursor..];
    if !tail.is_empty()
        && !tail.starts_with(|c: char| c.is_whitespace() || "，。；！？、)）".contains(c))
    {
        return Vec::new();
    }
    let Some(&(open, close, title, move_by)) = [
        ("- [", " ] ", "待办事项", 3),
        ("* [", " ] ", "待办事项", 3),
        ("[](", ")", "链接地址", 0),
        ("![", "]()", "图片说明和地址", 0),
        ("[[", "]]", "双链", 0),
        ("**", "**", "粗体", 0),
        ("~~", "~~", "删除线", 0),
        ("==", "==", "高亮", 0),
        ("$$", "$$", "数学公式", 0),
    ]
    .iter()
    .find(|(o, _, _, _)| line.ends_with(o)) else {
        return Vec::new();
    };
    let left = &line[..line.len() - open.len()];
    if left.ends_with('\\')
        || tail.starts_with(close)
        || input::in_block(before)
        || left.matches('`').count() % 2 != 0
        || (open == close && left.matches(open).count() % 2 != 0)
        || (move_by == 3 && !left.trim().is_empty())
    {
        return Vec::new();
    }
    vec![Item::edit(
        title,
        format!("补齐 {open}{close}"),
        cursor..cursor,
        close,
        move_by,
    )]
}
