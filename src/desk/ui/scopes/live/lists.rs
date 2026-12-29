//! List operations always produce one replacement in the source document.
use super::Range;
use gpui_kit::component::input::{Rope, RopeExt};

#[derive(Clone, Copy)]
pub(super) enum Command {
    Enter,
    Indent,
    Outdent,
}

pub(super) struct Edit {
    pub range: Range<usize>,
    pub insert: String,
    pub selection: Range<usize>,
}

#[derive(Debug)]
pub(super) struct Item {
    pub marker: Range<usize>,
    pub check: Option<usize>,
    number: Option<u32>,
}

fn spaces(line: &str) -> usize {
    line.len() - line.trim_start_matches([' ', '\t']).len()
}

pub(super) fn item(line: &str) -> Option<Item> {
    let start = spaces(line);
    let rest = &line[start..];
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let number = match (digits, rest.as_bytes().get(digits)?) {
        (0, b'-' | b'*' | b'+') => None,
        (1..=9, b'.' | b')') => Some(rest[..digits].parse().ok()?),
        _ => return None,
    };
    let mut end = start + digits + 1;
    let gap = spaces(&line[end..]);
    if gap == 0 {
        return None;
    }
    end += gap;
    let mut check = None;
    if matches!(
        line.as_bytes().get(end..end + 3),
        Some([b'[', b' ' | b'X' | b'x', b']'])
    ) && (end + 3 == line.len() || spaces(&line[end + 3..]) > 0)
    {
        check = Some(end + 1);
        end += 3 + spaces(&line[end + 3..]);
    }
    Some(Item {
        marker: start..end,
        check,
        number,
    })
}

pub(super) fn edit(text: &Rope, selection: Range<usize>, command: Command) -> Option<Edit> {
    let first = text.offset_to_point(selection.start).row;
    let base = text.line_start_offset(first);
    let line = text.slice_line(first).to_string();
    let head = item(&line)?;
    if matches!(command, Command::Enter) {
        if !selection.is_empty() || selection.start < base + head.marker.end {
            return None;
        }
        if line[head.marker.end..].trim().is_empty() {
            return Some(Edit {
                range: base..base + head.marker.end,
                insert: String::new(),
                selection: base..base,
            });
        }
        let mut prefix = line[..head.marker.end].to_string();
        if let Some(check) = head.check {
            prefix.replace_range(check..check + 1, " ");
            if prefix.ends_with(']') {
                prefix.push(' ')
            }
        }
        if let Some(n) = head.number {
            let start = head.marker.start;
            let count = prefix[start..]
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count();
            prefix.replace_range(start..start + count, &format!("{:0count$}", n + 1));
        }
        let newline = if line.ends_with('\r') || (base >= 2 && text.char_at(base - 2) == Some('\r'))
        {
            "\r\n"
        } else {
            "\n"
        };
        let insert = format!("{newline}{prefix}");
        let end = selection.start + insert.len();
        return Some(Edit {
            range: selection,
            insert,
            selection: end..end,
        });
    }
    let end = text.offset_to_point(selection.end);
    let last = if end.column == 0 && end.row > first {
        end.row - 1
    } else {
        end.row
    };
    let range = base..text.line_end_offset(last);
    let mut insert = String::new();
    let mut mapped = selection.clone();
    for row in first..=last {
        let start = text.line_start_offset(row);
        let line = text.slice_line(row).to_string();
        let remove = match command {
            Command::Indent => {
                insert.push_str("  ");
                0
            }
            _ if line.starts_with('\t') => 1,
            _ => line.bytes().take(2).take_while(|&b| b == b' ').count(),
        };
        for (source, dest) in [
            (selection.start, &mut mapped.start),
            (selection.end, &mut mapped.end),
        ] {
            if source >= start {
                *dest = base + insert.len() + source.saturating_sub(start + remove);
            }
        }
        insert.push_str(&line[remove..]);
        if row != last {
            insert.push('\n')
        }
    }
    Some(Edit {
        range,
        insert,
        selection: mapped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn apply(s: &str, sel: Range<usize>, c: Command) -> (String, Range<usize>) {
        let e = edit(&Rope::from(s), sel, c).unwrap();
        let mut out = s.to_owned();
        out.replace_range(e.range, &e.insert);
        (out, e.selection)
    }
    #[test]
    fn continue_and_exit_tasks_and_ordered_lists() {
        for (s, expected) in [
            ("  - [X] 组词👋", "  - [X] 组词👋\n  - [ ] "),
            ("09) 中文", "09) 中文\n10) "),
            ("•\r\n* abc", "•\r\n* abc\r\n* "),
            ("- [ ] ", ""),
            ("  + ", ""),
        ] {
            let (out, sel) = apply(s, s.len()..s.len(), Command::Enter);
            assert_eq!(out, expected);
            assert_eq!(sel, out.len()..out.len());
        }
        assert_eq!(apply("- 甲乙", 5..5, Command::Enter).0, "- 甲\n- 乙");
        assert!(item("2026.12.29").is_none());
        assert!(item("---").is_none());
    }
    #[test]
    fn indent_preserves_selection_and_crlf_and_excludes_next_line() {
        let s = "- 中文\r\n- 🍎\r\n- 末";
        let sel = 2..s.find("- 末").unwrap();
        let (out, range) = apply(s, sel.clone(), Command::Indent);
        assert_eq!(out, "  - 中文\r\n  - 🍎\r\n- 末");
        assert_eq!(range, 4..sel.end + 4);
        assert_eq!(apply(&out, range, Command::Outdent), (s.into(), sel));
    }
}
