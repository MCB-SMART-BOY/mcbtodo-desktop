//! Unified diff numbering adapted from gloridifice/e-agent b5b6c93,
//! crates/e-native-ui/src/content/code.rs (hunk_start).
//! Copyright (c) 2026 Koiro(gloridifice), MIT. See THIRD-PARTY-NOTICES.md.
//! Every character comes from the supplied call. Paths are NEVER opened.
use super::*;

const MAX_ROWS: usize = 512;
fn hunk_start(header: &str) -> Option<(usize, usize)> {
    let mut fields = header.strip_prefix("@@ ")?.split_whitespace();
    let mut start = |sign: char| {
        let mut range = fields.next()?.strip_prefix(sign)?.split(',');
        let n = range.next()?.parse().ok()?;
        if let Some(count) = range.next() {
            count.parse::<usize>().ok()?;
        }
        range.next().is_none().then_some(n)
    };
    let offsets = (start('-')?, start('+')?);
    (fields.next()? == "@@").then_some(offsets)
}

fn safe_line(s: &str) -> bool {
    !s.chars().any(|c| {
        (c.is_control() && c != '\t')
            || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200b}'|'\u{200f}')
    })
}
struct Line<'a> {
    a: Option<usize>,
    b: Option<usize>,
    mark: char,
    text: &'a str,
}
fn lines(diff: &str, fragment: bool) -> Option<Vec<Line<'_>>> {
    if diff.len() > 64 * 1024 || diff.is_empty() {
        return None;
    }
    let mut rows = Vec::new();
    let mut at = None;
    let mut changes = 0;
    for line in diff.lines() {
        if rows.len() == MAX_ROWS || !safe_line(line) {
            return None;
        }
        let mut row = Line {
            a: None,
            b: None,
            mark: ' ',
            text: line,
        };
        if line.starts_with("@@") {
            at = Some(hunk_start(line)?);
        } else if line == r"\ No newline at end of file"
            || at.is_none()
                && (line.starts_with("--- ")
                    || line.starts_with("+++ ")
                    || line.starts_with("diff --git ")
                    || line.starts_with("index "))
        {
            // Keep the header and no-final-newline markers visible.
        } else {
            if !fragment && at.is_none() {
                return None;
            }
            let c = line.chars().next()?;
            if !matches!(c, '+' | '-' | ' ') {
                return None;
            }
            changes += usize::from(c != ' ');
            row.mark = c;
            row.text = &line[1..];
            if let Some((a, b)) = at.as_mut() {
                if c != '+' {
                    row.a = Some(*a);
                    *a = a.checked_add(1)?;
                }
                if c != '-' {
                    row.b = Some(*b);
                    *b = b.checked_add(1)?;
                }
            }
        }
        rows.push(row);
    }
    (changes > 0).then_some(rows)
}
fn gutter(n: Option<usize>, narrow: bool) -> Div {
    div()
        .flex_none()
        .w(px(if narrow { 30. } else { 40. }))
        .pr_1()
        .text_right()
        .text_color(rgb(colors().muted))
        .text_size(px(12.))
        .child(n.map(|n| n.to_string()).unwrap_or_default())
}
/// Tighten the accent only for a single adjacent old/new pair.
/// String slices are always taken at character boundaries.
fn changed(a: &str, b: &str) -> std::ops::Range<usize> {
    let start = a
        .chars()
        .zip(b.chars())
        .take_while(|(x, y)| x == y)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let suffix = a[start..]
        .chars()
        .rev()
        .zip(b[start..].chars().rev())
        .take_while(|(x, y)| x == y)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    start..a.len() - suffix
}
fn render(rows: Vec<Line<'_>>, narrow: bool) -> Div {
    let mut block = column()
        .min_w_0()
        .flex_none()
        .gap_0()
        .font_family("Maple Mono NF CN")
        .text_size(px(if narrow { 12. } else { 13. }))
        .line_height(px(22.));
    for (i, line) in rows.iter().enumerate() {
        let ink = match line.mark {
            '+' => colors().positive,
            '-' => colors().red,
            _ => colors().muted,
        };
        let mut code = gpui_kit::StyledText::new(line.text.to_owned());
        let start = i.saturating_sub(usize::from(line.mark == '+'));
        if line.mark != ' '
            && rows[start].mark == '-'
            && rows.get(start + 1).is_some_and(|l| l.mark == '+')
            && (start == 0 || rows[start - 1].mark != '-')
            && rows.get(start + 2).is_none_or(|l| l.mark != '+')
        {
            let other = rows[if i == start { start + 1 } else { start }].text;
            let span = changed(line.text, other);
            if !span.is_empty() {
                code = code.with_highlights([(
                    span,
                    gpui_kit::HighlightStyle {
                        background_color: Some(rgb(ink).opacity(0.26).into()),
                        ..Default::default()
                    },
                )]);
            }
        }
        let content = div().flex_none().whitespace_nowrap().child(code);
        let mut r = row()
            .flex_none()
            .gap_1()
            .child(gutter(line.a, narrow))
            .child(gutter(line.b, narrow))
            .child(
                div()
                    .flex_none()
                    .w(px(if narrow { 9. } else { 14. }))
                    .text_color(rgb(ink))
                    .child(line.mark.to_string()),
            )
            .child(content);
        if line.mark != ' ' {
            r = r.bg(rgb(ink).opacity(0.1));
        }
        block = block.child(r);
    }
    block
}
pub(super) fn unified(detail: &str) -> Option<Div> {
    lines(detail, false).map(|lines| render(lines, true))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    path: String,
    kind: Kind,
    diff: String,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Kind {
    #[serde(rename = "type")]
    operation: String,
    move_path: Option<String>,
}
fn files(detail: &str) -> Option<Vec<File>> {
    if detail.len() > 64 * 1024 {
        return None;
    }
    let files: Vec<File> = serde_json::from_str(detail).ok()?;
    if files.is_empty() || files.len() > 32 {
        return None;
    }
    let mut count = 0;
    for file in &files {
        if file.path.trim().is_empty()
            || !safe_line(&file.path)
            || file.kind.move_path.is_some()
            || !matches!(file.kind.operation.as_str(), "update" | "add" | "delete")
        {
            return None;
        }
        count += lines(&file.diff, true)?.len();
        if count > MAX_ROWS {
            return None;
        }
    }
    Some(files)
}
pub(in crate::desk::ui::chat) fn summary(detail: &str) -> Option<String> {
    let files = files(detail)?;
    if files.len() != 1 {
        return Some(format!("{} 个文件", files.len()));
    }
    Some(files[0].path.rsplit(['/', '\\']).next()?.to_owned())
}

/// A provider-supplied add/delete may contain whole-file plaintext rather than
/// a patch. Preserve the original request if a single file is not projectable.
pub(in crate::desk::ui::chat) fn codex(name: &str, detail: &str, narrow: bool) -> Option<Div> {
    if !matches!(name, "Codex · 修改文件" | "fileChange") {
        return None;
    }
    let files = files(detail)?;
    let mut all = column().flex_none().gap_2();
    for file in files {
        let lines = lines(&file.diff, true)?;
        let adds = lines.iter().filter(|l| l.mark == '+').count();
        let removes = lines.iter().filter(|l| l.mark == '-').count();
        let head = row()
            .flex_none()
            .gap_1p5()
            .child(icon(Icon::File, colors().muted))
            .child(
                caption(file.path)
                    .flex_none()
                    .text_color(rgb(colors().text)),
            )
            .child(caption(match file.kind.operation.as_str() {
                "update" => "修改",
                "add" => "新增",
                "delete" => "删除",
                _ => return None,
            }))
            .child(caption(format!("+{adds}")).text_color(rgb(colors().positive)))
            .child(caption(format!("−{removes}")).text_color(rgb(colors().red)));
        all = all.child(head).child(render(lines, narrow));
    }
    Some(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn emphasis_tracks_only_the_changed_glyphs() {
        let old = "潮汐 00:02:13,080 — 00:02:15,640";
        let new = old.replace("080", "320");
        assert_eq!(&old[changed(old, &new)], "08");
        assert_eq!(&new[changed(&new, old)], "32");
        assert_eq!(&"潮😀汐"[changed("潮😀汐", "潮汐")], "😀");
        assert!(changed("潮汐", "潮😄汐").is_empty());
        assert!(changed(old, old).is_empty());
    }

    #[test]
    fn cue_number_is_not_the_changed_line() {
        let patch = "@@ -165,3 +165,3 @@\n 42\n-00:02:13,080\n+00:02:13,320\n 潮汐\n@@ -202 +211 @@\n-旧\n+新";
        let rows = lines(patch, false).unwrap();
        assert_eq!(
            (rows[1].a, rows[1].b, rows[1].text),
            (Some(165), Some(165), "42")
        );
        assert_eq!((rows[2].a, rows[2].b), (Some(166), None));
        assert_eq!((rows[3].a, rows[3].b), (None, Some(166)));
        assert_eq!(rows[6].a, Some(202));
        assert_eq!(rows[7].b, Some(211));
    }
    #[test]
    fn malformed_oversized_or_unknown_fields_keep_full_arguments() {
        let mut request =
            serde_json::json!([{"path":"a.srt","kind":{"type":"update"},"diff":"-old\n+new"}]);
        assert!(files(&request.to_string()).is_some());
        request[0]["extra"] = true.into();
        assert!(files(&request.to_string()).is_none());
        assert!(lines("++3\n-1", false).is_none());
        assert!(lines("@@ -1 +2\n+x", false).is_none());
        assert!(lines("−a\n+\u{202e}b", true).is_none());
        assert!(lines(&"+1\n".repeat(MAX_ROWS + 1), true).is_none());
        assert!(lines(&format!("@@ -{} +2 @@\n-a", usize::MAX), false).is_none());
    }
}
