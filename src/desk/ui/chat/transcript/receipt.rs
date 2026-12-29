//! A reading shortcut. Recognizing an old quote never identifies a live work.
use super::*;

#[derive(Debug, PartialEq)]
struct Digest<'a> {
    title: &'a str,
    outcome: Option<&'a str>,
    lines: usize,
}

// Only a block consisting entirely of the generated quoting form qualifies.
// Leave mixed prompts, requests with attachments and nested briefs intact.
// Even a perfect match is just attributed text, never an action or permission.
fn digest(text: &str) -> Option<Digest<'_>> {
    let mut lines = text.lines();
    let header = lines.next()?.strip_prefix("> 工作交接 · ")?;
    let (name, revision) = header.rsplit_once("   #")?;
    let (work, revision) = revision.split_once(" · 修订 ")?;
    if name.trim().is_empty()
        || work.len() != 8
        || !work.bytes().all(|b| b.is_ascii_hexdigit())
        || revision.parse::<u64>().is_err()
    {
        return None;
    }
    let mut count = 1;
    let mut outcome = None;
    let mut next = false;
    let mut board = true;
    for line in lines {
        let body = line.strip_prefix("> ")?;
        if body.starts_with("工作交接 · ") {
            return None;
        }
        // Older briefs could put editable role guidance before the outcome.
        // Once outside board fields, identical headings are unverified prose.
        if matches!(body, "复核意见" | "项目笔记 · 待核实" | "角色说明 · 待核实")
        {
            board = false;
        }
        if board && next && !body.trim().is_empty() && body != "共享成果" {
            outcome = Some(body);
        }
        next = board && outcome.is_none() && body == "共享成果";
        count += 1;
    }
    (count > 1).then_some(Digest {
        title: name.trim(),
        outcome,
        lines: count,
    })
}

pub(super) fn quote(
    app: &Workbench,
    key: &Arc<Anchor>,
    cx: &mut Context<Workbench>,
) -> Option<Div> {
    let state = &app.chat_panels.transcript;
    if key.raw || !key.user || state.find.is_some() {
        return None;
    }
    let text = key.body();
    let brief = digest(text)?;
    let expanded = state.expanded_brief.as_deref() == Some(key.as_ref());
    let original = key.clone();
    let c = colors();
    let control = control(("brief-text", key.index))
        .px_0()
        .h(px(if app.viewport_width() < 700. {
            40.
        } else {
            24.
        }))
        .child(icon(
            if expanded { Icon::Down } else { Icon::Right },
            c.muted,
        ))
        .child(caption(if expanded {
            "收起原文".to_owned()
        } else {
            format!("展开原文 · {} 行", brief.lines)
        }))
        .on_click(cx.listener(move |app, _, _, cx| {
            if original.matches(app) {
                // Opening an older quote is a reading action. Following the
                // bottom would immediately scroll its toggle out of reach.
                if !expanded {
                    app.follow_latest = false;
                    app.chat_panels.motion.stop();
                    if let Some((_, row)) = app
                        .chat_panels
                        .transcript
                        .rows
                        .borrow()
                        .iter()
                        .find(|(i, _)| *i == original.index)
                    {
                        app.history.scroll_to_top_of_item(*row);
                    }
                }
                app.chat_panels.transcript.expanded_brief = (!expanded).then(|| original.clone());
                cx.notify();
            }
        }));
    let mut body = card(&brief).child(row().child(control));
    if expanded {
        body = body.child(rule()).child(
            div()
                .min_w_0()
                .text_size(px(14.))
                .line_height(px(24.))
                .child(text.to_owned()),
        );
    }
    Some(body)
}

/// The request isn't a stable message yet. Do not attach controls for
/// an index that might be reused when the reply is persisted.
pub(super) fn pending(text: &str) -> Option<Div> {
    let brief = digest(text)?;
    Some(card(&brief).child(caption(format!("交接原文 · {} 行", brief.lines))))
}

fn card(brief: &Digest<'_>) -> Div {
    let c = colors();
    let mut body = column().min_w_0().gap(px(4.)).child(
        row()
            .gap(px(6.))
            .child(icon(Icon::Paperclip, c.muted))
            .child(caption("工作交接").flex_none())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::reading::inline(brief.title)),
            ),
    );
    if let Some(line) = brief.outcome {
        body = body.child(
            div()
                .max_w_full()
                .whitespace_normal()
                .text_size(px(14.))
                .line_height(px(22.))
                .child(crate::reading::inline(&trim_line(line, 80))),
        );
    }
    body
}

fn trim_line(s: &str, limit: usize) -> String {
    if let Some((i, _)) = s.char_indices().nth(limit) {
        format!("{}…", &s[..i])
    } else {
        s.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "> 工作交接 · 核对 #42 的字幕   #a1b2c3d4 · 修订 4\n> 已提交，待复核\n";

    #[test]
    fn only_the_complete_quoted_handoff_can_be_summarized() {
        let s = format!(
            "{START}> 项目协调 · 放映\n> 执行轮次 123\n> 共享成果\n> 提前了 240 毫秒\n> 项目笔记 · 待核实\n> 以 24 帧为准\n"
        );
        let r = digest(&s).unwrap();
        assert_eq!(r.title, "核对 #42 的字幕");
        assert_eq!(r.outcome, Some("提前了 240 毫秒"));
        assert_eq!(r.lines, 8);
        assert_eq!(r, digest(&s.replace('\n', "\r\n")).unwrap());
        for mixed in [
            format!("先看这句\n{s}"),
            format!("{s}\n别忘记我的要求"),
            format!("{s}〔本轮附件 · 原件不随消息保存〕"),
            s.replace("a1b2c3d4", "123"),
            s.replace("修订 4", "修订 未知"),
            s.replace("共享成果", "工作交接 · 另一个   #01234567 · 修订 1"),
            "> 工作交接 · 标题".to_owned(),
        ] {
            assert!(digest(&mixed).is_none());
        }
    }

    #[test]
    fn ordinary_notes_and_empty_shared_results_never_turn_into_outcomes() {
        let s = format!("{START}> 执行轮次 123\n> 共享成果\n> 复核意见\n> 需要确认\n");
        assert_eq!(digest(&s).unwrap().outcome, None);
        assert_eq!(digest(START).unwrap().outcome, None);
        assert!(digest("> 我引用一段\n> 请核实").is_none());
        for boundary in ["项目笔记 · 待核实", "角色说明 · 待核实", "复核意见"] {
            let note = format!("{START}> {boundary}\n> 共享成果\n> 不应成为成果\n");
            assert_eq!(digest(&note).unwrap().outcome, None);
            let actual =
                format!("{START}> 共享成果\n> 交付原文\n> {boundary}\n> 共享成果\n> 设想\n");
            assert_eq!(digest(&actual).unwrap().outcome, Some("交付原文"));
        }
    }
}
