use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) enum Format {
    Bold,
    Italic,
    Code,
    Fence,
    Quote,
    List,
    Task,
}

pub(super) struct Change {
    pub range: Range<usize>,
    pub insert: String,
    pub selection: Range<usize>,
}

impl Format {
    pub fn replace(self, text: &str, range: Range<usize>) -> Change {
        let chosen = &text[range.clone()];
        let (left, right, removable) = match self {
            Self::Bold => ("**", "**", true),
            Self::Italic => {
                // A single '*' must not consume half of '**bold**'.
                let stars = text[..range.start]
                    .bytes()
                    .rev()
                    .take_while(|&b| b == b'*')
                    .count();
                ("*", "*", stars % 2 == 1)
            }
            Self::Code if !chosen.contains('\n') => {
                let ticks = "`".repeat(longest_ticks(chosen) + 1);
                if chosen.starts_with('`') || chosen.ends_with('`') {
                    return surround(
                        text,
                        range,
                        &format!("{ticks} "),
                        &format!(" {ticks}"),
                        true,
                    );
                }
                return surround(text, range, &ticks, &ticks, true);
            }
            Self::Code | Self::Fence => return fence(text, range),
            Self::Quote => return prefix(text, range, "> "),
            Self::List => return prefix(text, range, "- "),
            Self::Task => return prefix(text, range, "- [ ] "),
        };
        surround(text, range, left, right, removable)
    }
}

fn surround(text: &str, range: Range<usize>, left: &str, right: &str, removable: bool) -> Change {
    let chosen = &text[range.clone()];
    if removable && text[..range.start].ends_with(left) && text[range.end..].starts_with(right) {
        let start = range.start - left.len();
        return Change {
            range: start..range.end + right.len(),
            insert: chosen.to_owned(),
            selection: start..start + chosen.len(),
        };
    }
    let start = range.start + left.len();
    Change {
        range,
        insert: format!("{left}{chosen}{right}"),
        selection: start..start + chosen.len(),
    }
}

fn longest_ticks(chosen: &str) -> usize {
    chosen
        .split(|ch| ch != '`')
        .map(str::len)
        .max()
        .unwrap_or(0)
}

fn fence(text: &str, range: Range<usize>) -> Change {
    let chosen = &text[range.clone()];
    let fence = "`".repeat(3.max(longest_ticks(chosen) + 1));
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut insert = String::new();
    if range.start > 0 && !text[..range.start].ends_with('\n') {
        insert.push_str(newline);
    }
    insert.push_str(&fence);
    insert.push_str(newline);
    let start = range.start + insert.len();
    insert.push_str(chosen);
    if !chosen.ends_with('\n') {
        insert.push_str(newline);
    }
    insert.push_str(&fence);
    if range.end < text.len() && !text[range.end..].starts_with(['\r', '\n']) {
        insert.push_str(newline);
    }
    Change {
        range,
        insert,
        selection: start..start + chosen.len(),
    }
}

fn prefix(text: &str, selection: Range<usize>, marker: &str) -> Change {
    let start = text[..selection.start].rfind('\n').map_or(0, |i| i + 1);
    let end = if !selection.is_empty() && text[..selection.end].ends_with('\n') {
        selection.end - 1
    } else {
        text[selection.end..]
            .find('\n')
            .map_or(text.len(), |i| selection.end + i)
    };
    let lines = text[start..end].split('\n');
    let remove = lines.clone().all(|s| s.starts_with(marker));
    let mut insert = String::new();
    for (index, line) in lines.enumerate() {
        if index > 0 {
            insert.push('\n');
        }
        if remove {
            insert.push_str(&line[marker.len()..]);
        } else {
            insert.push_str(marker);
            insert.push_str(line);
        }
    }
    let selection = if selection.is_empty() {
        let caret = if remove {
            selection.start.saturating_sub(marker.len()).max(start)
        } else {
            selection.start + marker.len()
        };
        caret..caret
    } else {
        start..start + insert.len()
    };
    Change {
        range: start..end,
        insert,
        selection,
    }
}
