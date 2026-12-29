//! Identify the structural rows that cannot be parsed in isolation. Keep the
//! original row numbers even for folded display equations and table rules.
use super::{Range, projection::Fence, prose};
use ::markdown::mdast::{AlignKind, Node};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Columns {
    pub count: usize,
    pub right: u32,
    pub center: u32,
    pub header: bool,
}

fn columns(header: &str, rule: &str) -> Option<Columns> {
    if !header.contains('|')
        || !rule.contains('-')
        || !rule
            .bytes()
            .all(|b| b.is_ascii_whitespace() || b"|-:".contains(&b))
    {
        return None;
    }
    let Node::Root(root) = prose::parse(&format!("{header}\n{rule}"))? else {
        return None;
    };
    let Node::Table(table) = root.children.first()? else {
        return None;
    };
    let count = table.align.len();
    if !(1..=32).contains(&count) {
        return None;
    }
    let mask = |which| {
        table.align.iter().enumerate().fold(
            0,
            |bits, (i, a)| if *a == which { bits | 1 << i } else { bits },
        )
    };
    Some(Columns {
        count,
        right: mask(AlignKind::Right),
        center: mask(AlignKind::Center),
        header: true,
    })
}

pub(super) fn structure(lines: &[&str], fences: &mut [Fence]) {
    use Fence::*;
    let mut i = 0;
    while i < lines.len() {
        if matches!(fences[i], Opening(_)) && lines[i].trim_start().starts_with('$') {
            let mut last = i + 1;
            while last < fences.len() && fences[last] == Code {
                last += 1;
            }
            if last < fences.len()
                && fences[last] == Closing
                && last > i + 1
                && lines[i + 1..last]
                    .iter()
                    .map(|l| l.len() + 1)
                    .sum::<usize>()
                    <= 4096
            {
                fences[i..=last].fill(Equation { first: i, last });
            }
            i = last + 1;
            continue;
        }
        if fences[i] == None
            && lines[i].is_empty()
            && let Some(next) = lines.get(i + 1)
        {
            let text = next.trim_start();
            let title = text.trim_start_matches('#');
            if (1..=6).contains(&(text.len() - title.len())) && title.starts_with([' ', '\t']) {
                fences[i] = BeforeHeading;
            }
        }
        if fences[i] == None
            && let Some(tag) = prose::callout(lines[i])
        {
            let (_, bg, fg) = prose::render::callout_style(tag);
            let start = i;
            while i < lines.len() && fences[i] == None && lines[i].trim_start().starts_with('>') {
                let last = lines
                    .get(i + 1)
                    .is_none_or(|s| !s.trim_start().starts_with('>'));
                fences[i] = Callout {
                    bg,
                    fg,
                    first: i == start,
                    last,
                };
                i += 1;
            }
            continue;
        }
        if i + 1 < lines.len()
            && fences[i] == None
            && fences[i + 1] == None
            && let Some(mut cols) = columns(lines[i], lines[i + 1])
        {
            fences[i] = Grid(cols);
            fences[i + 1] = Rule;
            i += 2;
            cols.header = false;
            while i < lines.len() && fences[i] == None && lines[i].contains('|') {
                fences[i] = Grid(cols);
                i += 1;
            }
        } else {
            i += 1;
        }
    }
}

// GFM separators exclude escaped pipes. Keep extra cells instead of
// silently truncating incomplete rows while the user is typing.
pub(super) fn cells(line: &str) -> Vec<Range<usize>> {
    let mut cells = Vec::new();
    let mut escaped = false;
    let trim = line.trim();
    let mut start = line.len() - line.trim_start().len();
    let end = start + trim.len();
    start += usize::from(trim.starts_with('|'));
    for (i, c) in line.bytes().enumerate().take(end).skip(start) {
        if c == b'|' && !escaped {
            cells.push(start..i);
            start = i + 1;
        }
        escaped = c == b'\\' && !escaped;
    }
    if start < end {
        cells.push(start..end);
    }
    for range in &mut cells {
        let part = &line[range.clone()];
        range.start += part.len() - part.trim_start().len();
        range.end = range.start + part.trim().len();
    }
    cells
}

#[test]
fn gfm_layout_keeps_exact_cell_offsets_and_skips_fenced_tables() {
    use super::projection::fences;
    let body = "| 场次 🍎 | a\\|b |  42   |";
    let f = fences(&format!(
        "|场|时|座|\n|---|:-:|-:|\n{body}\n\n~~~\na|b\n-|--\n~~~\n$$\n1+2\n$$"
    ));
    let Fence::Grid(cols) = f[2] else {
        panic!("{f:?}")
    };
    assert_eq!((cols.count, cols.right, cols.center), (3, 4, 2));
    assert_eq!(
        cells(body)
            .into_iter()
            .map(|r| &body[r])
            .collect::<Vec<_>>(),
        ["场次 🍎", "a\\|b", "42"]
    );
    assert_eq!(f[6], Fence::Code);
    assert_eq!(f[9], Fence::Equation { first: 8, last: 10 });
}
