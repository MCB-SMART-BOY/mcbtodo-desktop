//! Draft-only references. No hidden context travels with a literal quotation.
use super::*;

use std::ops::Range;
use transcript::Origin;
// Keep one compact strip regardless of the number of excerpts.
const LIMIT: usize = 16;

struct Entry {
    literal: String,
    source: Option<Origin>,
}

#[derive(Default)]
pub(super) struct Quotes {
    items: Vec<Entry>,
    current: usize,
}

impl Quotes {
    fn range(&self, i: usize, line: &str) -> Option<Range<usize>> {
        history::unique_quote(line, &self.items.get(i)?.literal)
    }
    fn available(&self, line: &str) -> Vec<usize> {
        (0..self.items.len())
            .filter(|i| self.range(*i, line).is_some())
            .collect()
    }
    fn record(
        &mut self,
        line: &str,
        literal: String,
        source: Option<Origin>,
    ) -> Result<(), &'static str> {
        self.items
            .retain(|x| history::contains_quote(line, &x.literal));
        if history::contains_quote(line, &literal)
            || self
                .items
                .iter()
                .any(|x| history::contains_quote(&literal, &x.literal))
        {
            return Err("草稿已含这段引用，未重复插入。");
        }
        if self.items.len() >= LIMIT {
            return Err("一条消息最多标记 16 段引用，请先移除一段。");
        }
        self.current = self.items.len();
        self.items.push(Entry { literal, source });
        Ok(())
    }
}

impl Workbench {
    pub(in crate::desk::ui::chat) fn quote_chat(
        &mut self,
        text: &str,
        source: Option<Origin>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.input.read(cx);
        if self.page != Page::Chat
            || self.read_denied
            || self.offline.is_some()
            || field.is_composing()
            || text.trim().is_empty()
        {
            return;
        }
        let original = field.value();
        if original.trim_start().starts_with('/') || text.contains('\0') || text.len() > 4096 {
            self.error = Some("请在普通消息里引用较短段落，原草稿已保留。".into());
            cx.notify();
            return;
        }
        let mut quote = text
            .split('\n')
            .map(|s| format!("> {s}"))
            .collect::<Vec<_>>()
            .join("\n");
        let caret = field.cursor();
        if caret > 0 && !original[..caret].ends_with('\n') {
            quote.insert(0, '\n');
        }
        quote.push('\n');
        if original.len() + quote.len() > 4096 {
            self.error =
                Some("加入引用后超过 4096 个 UTF-8 字节，请缩小选段。原草稿已保留。".into());
            cx.notify();
            return;
        }
        if let Err(reason) = self
            .writing_mut()
            .quotes
            .record(&original, quote.clone(), source)
        {
            self.error = Some(reason.into());
            cx.notify();
            return;
        }
        self.input.update(cx, |field, cx| {
            field.insert(quote, w, cx);
            field.focus(w, cx);
        });
        cx.notify();
    }

    pub(super) fn quote_strip(&self, line: &str, cx: &mut Context<Self>) -> Option<Div> {
        let quotes = &self.writing()?.quotes;
        let present = quotes.available(line);
        let pos = present
            .iter()
            .position(|i| *i == quotes.current)
            .unwrap_or(0);
        let index = *present.get(pos)?;
        let entry = &quotes.items[index];
        let key = state::Key::of(&self.shown);
        let version = self.input_version;
        let mut strip = row().min_w_0().gap_1().flex_none();
        let total = present.len();
        if total > 1 {
            let next = present[(pos + 1) % total];
            strip = strip.child(
                control("next-quote")
                    .aria_label("下一段引用")
                    .child(format!("{} / {total}", pos + 1))
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if key == state::Key::of(&app.shown) && version == app.input_version {
                            app.writing_mut().quotes.current = next;
                            cx.notify();
                        }
                    })),
            );
        }
        let label = entry
            .literal
            .trim()
            .trim_start_matches("> ")
            .lines()
            .next()
            .unwrap_or_default();
        strip = strip.child(
            caption(format!("引用  {label}"))
                .truncate()
                .flex_1()
                .min_w_0(),
        );
        if let Some(source) = entry.source.clone() {
            strip = strip.child(control("locate-quote").child("原文").on_click(cx.listener(
                move |app, _, w, cx| {
                    if key == state::Key::of(&app.shown) && version == app.input_version {
                        source.show(app, w, cx);
                    }
                },
            )));
        }
        Some(
            strip.child(
                control("remove-quote")
                    .child(if total == 1 {
                        "移除引用"
                    } else {
                        "移除此段"
                    })
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if key != state::Key::of(&app.shown)
                            || app.input_version != version
                            || app.chat_input_composing(cx)
                        {
                            return;
                        }
                        let body = app.input.read(cx).value();
                        let Some(at) = app.writing().and_then(|t| t.quotes.range(index, &body))
                        else {
                            return;
                        };
                        app.input.update(cx, |field, cx| {
                            field.set_selected_range(at, cx);
                            field.replace("", w, cx);
                            field.focus(w, cx);
                        });
                        app.writing_mut().quotes.items.remove(index);
                        cx.notify();
                    })),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_changed_reference_does_not_hide_another_or_delete_free_text() {
        let mut list = Quotes::default();
        list.record("", "> 甲\n".into(), None).unwrap();
        list.record("> 甲\n", "> 乙\n".into(), None).unwrap();
        assert_eq!(list.available("> 甲\n> 乙\n").len(), 2);
        assert_eq!(list.available("> 修改\n> 乙\n"), vec![1]);
        assert_eq!(list.available("> 甲\n> 甲\n> 乙\n"), vec![1]);
        let mut line = String::from("问题\n> 乙\n> 甲\n笔记");
        let r = list.range(1, &line).unwrap();
        line.replace_range(r, "");
        assert_eq!(line, "问题\n> 甲\n笔记");
    }

    #[test]
    fn removal_keeps_the_line_break_before_an_added_annotation() {
        let mut list = Quotes::default();
        list.record("问题", "\n> 甲\n".into(), None).unwrap();
        for (text, expected) in [
            ("问题\n> 甲\n", "问题"),
            ("问题\n> 甲\n附注", "问题\n附注"),
            ("问题\n> 甲\n  附注", "问题\n  附注"),
            ("问题\n> 甲\n> 乙\n", "问题\n> 乙\n"),
        ] {
            let mut line = text.to_owned();
            line.replace_range(list.range(0, text).unwrap(), "");
            assert_eq!(line, expected);
        }
    }

    #[test]
    fn inline_text_does_not_claim_a_whole_line_reference() {
        let mut list = Quotes::default();
        assert!(list.record("注释> 甲\n", "> 甲\n".into(), None).is_err());
        list.record("", "> 甲\n".into(), None).unwrap();
        assert!(list.available("注释> 甲\n").is_empty());
        assert!(list.available("注释> 甲\n> 甲\n尾注").is_empty());
        assert_eq!(list.available("注释\n> 甲\n尾注"), vec![0]);
    }

    #[test]
    fn no_duplicate_keys_and_old_text_can_be_removed_to_make_room() {
        let mut list = Quotes::default();
        let mut line = String::new();
        for i in 0..LIMIT {
            let text = format!("> {i}\n");
            list.record(&line, text.clone(), None).unwrap();
            line.push_str(&text);
        }
        assert!(list.record(&line, "> 追加\n".into(), None).is_err());
        line = line.replacen("> 0\n", "", 1);
        assert!(list.record(&line, "> 1\n".into(), None).is_err());
        assert!(list.record(&line, "> 追加\n".into(), None).is_ok());
        assert_eq!(list.items.len(), LIMIT);
    }
}
