//! A quoted handoff is editable text, not a board operation.
use super::*;
use std::borrow::Cow;

const MARK: &str = " · 交接核对 ";
const KEY_LENGTH: usize = 12;

impl Brief {
    // Recovery stores only the editable text. Keep a short freshness marker
    // on the quoted status line, never in the title or the JSON exchange.
    // This does not authenticate the text or grant access. In particular, no
    // role, project note, result or invisible prerequisite is part of the key.
    pub(super) fn status_line(&self) -> String {
        let mut blockers = self.blocked_by.clone();
        blockers.sort_unstable();
        let observed = serde_json::json!([
            VERSION,
            self.root,
            self.epoch,
            self.scope,
            self.rev,
            self.title,
            self.stage,
            self.due,
            self.run,
            blockers,
            self.outside_blockers
        ]);
        let key = Id::new_v5(&self.item, observed.to_string().as_bytes());
        format!(
            "{}{MARK}{}",
            self.stage_label(),
            &key.simple().to_string()[..KEY_LENGTH]
        )
    }
}

fn quote(line: &str) -> Option<&str> {
    line.trim_start().strip_prefix('>').map(str::trim_start)
}

// Search the original bytes. Mask only the generated marker in the short
// excerpt: the caller slices at the original UTF-8 offsets and folds spaces.
pub(in crate::desk::ui::chat) fn excerpt_source(text: &str) -> Cow<'_, str> {
    if !text.contains(MARK) {
        return Cow::Borrowed(text);
    }
    let mut source = Cow::Borrowed(text);
    let mut offset = 0;
    let mut heading = false;
    for line in text.split_inclusive('\n') {
        let row = line.trim_end();
        if heading
            && let Some((_, key)) = quote(row).and_then(|s| s.rsplit_once(MARK))
            && key.len() == KEY_LENGTH
            && key.bytes().all(|b| b.is_ascii_hexdigit())
        {
            let end = offset + row.len();
            let n = MARK.len() + KEY_LENGTH;
            source.to_mut().replace_range(end - n..end, &" ".repeat(n));
        }
        heading = quote(row)
            .and_then(|s| s.strip_prefix("工作交接 · "))
            .and_then(|s| s.rsplit_once("   #"))
            .and_then(|(_, tail)| tail.split_once(" · 修订 "))
            .is_some_and(|(work, rev)| {
                work.len() == 8
                    && work.bytes().all(|b| b.is_ascii_hexdigit())
                    && rev.parse::<u64>().is_ok()
            });
        offset += line.len();
    }
    source
}

// Human-editable text does not constitute authority. On dispatch, recheck the
// live work behind a visible handoff, including after explicit draft recovery.
pub(in crate::desk::ui::chat) fn check_reference(
    desk: &Desk,
    text: &str,
    can_share: bool,
) -> std::result::Result<(), String> {
    validate(desk, text, can_share).map(|_| ())
}

impl ComposerInput {
    // An explicit /ask and a routed message must check the same text. The
    // boolean tells the dispatch worker to re-read the live authority/cursor.
    pub(in crate::desk) fn check_embedded_reference(
        &self,
        desk: &Desk,
    ) -> std::result::Result<bool, String> {
        if !self.asks() {
            return Ok(false);
        }
        let prompt = match self {
            Self::Text(line) => prompt_text(line),
            Self::Question { entered, .. } => entered,
        };
        validate(desk, prompt, desk.agent_access().focus)
    }
}

fn is_reference(line: &str) -> bool {
    line.starts_with("工作交接 ·") || line.starts_with(role::ROUTE) || recap::excerpt_heading(line)
}

// Presentation only. The send path validates the reference, target and
// revision on the worker even if a material chip is no longer attached.
pub(in crate::desk::ui::chat) fn has_reference(prompt: &str) -> bool {
    prompt.contains('>') && prompt.lines().filter_map(quote).any(is_reference)
}

fn validate(desk: &Desk, text: &str, can_share: bool) -> std::result::Result<bool, String> {
    let mut referenced = false;
    let mut lines = text.lines().peekable();
    while let Some(raw) = lines.next() {
        let Some(line) = quote(raw) else { continue };
        if !is_reference(line) {
            continue;
        }
        let brief = line.starts_with("工作交接 ·");
        let route = line.strip_prefix(role::ROUTE);
        referenced = true;
        if !can_share {
            return Err("当前接收方的材料权限已关闭。请核对权限，或移除摘录。".into());
        }
        if let Some(target) = route
            && !role::accepts(target, desk.agent_name(), desk.active_model().map(|m| m.0))
        {
            let reason = role::connection_hint(target, desk.agent_name(), desk.active_model())
                .unwrap_or("请先选择交接单中建议的程序和模型。");
            return Err(format!("{reason}也可在核对后移除接收方这一行。"));
        }
        if !brief {
            continue;
        }
        let Some(current) = desk
            .view
            .rows
            .iter()
            .find(|r| Some(r.item.id) == desk.focus)
            .and_then(|r| Brief::new(desk, r).ok())
            .filter(|b| b.title_line() == line)
        else {
            return Err("原交接工作或修订已变化，请先回到该工作核对，或重新生成交接单。".into());
        };
        if lines.next().and_then(quote) != Some(current.status_line().as_str()) {
            return Err(
                "交接信息已变化或不完整，请核对当前工作、前置条件和执行轮次后重新交接。".into(),
            );
        }
        // A person can omit individual fields or edit the prose. Compare only
        // retained board fields, never interpret notes or results as commands.
        let fields = current.board_fields(false);
        while let Some(field) = lines.peek().and_then(|s| quote(s)) {
            if !["截止 ", "执行轮次 ", "未完成的前置工作 ", "范围外还有 "]
                .iter()
                .any(|prefix| field.starts_with(prefix))
            {
                break;
            }
            if !fields.iter().any(|expected| expected == field) {
                return Err("交接内容与当前工作不一致，请核对截止、前置条件和执行轮次。".into());
            }
            lines.next();
        }
    }
    Ok(referenced)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_cannot_hide_the_first_quoted_work_behind_a_command() {
        let desk = crate::desk::tests::desk();
        let missing = "> 工作交接 · 已撤回的范围   #12345678 · 修订 4\n> 不再可用";
        for prefix in ["/ask ", " /ask\t", "/ask --focus ", "/ask --focus\n"] {
            let question = ComposerInput::Text(format!("{prefix}{missing}"));
            assert!(
                question.check_embedded_reference(&desk).is_err(),
                "{prefix}"
            );
        }
        let note = ComposerInput::Text(missing.into());
        assert_eq!(note.check_embedded_reference(&desk), Ok(false));
        assert_eq!(validate(&desk, "> 前文摘录 · 仅作参考", true), Ok(true));
        assert_eq!(validate(&desk, "> 普通引用", false), Ok(false));
        assert_eq!(validate(&desk, "核对 **字幕**", false), Ok(false));
    }
}
