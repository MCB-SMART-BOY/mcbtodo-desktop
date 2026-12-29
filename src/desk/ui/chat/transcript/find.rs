//! The scroll handle indexes immediate children, not SDK messages.
//! Navigation pairs and local-note receipts each take a single row.
use super::*;

pub(super) struct Find {
    field: Entity<InputState>,
    hits: Vec<(usize, usize)>,
    cursor: usize,
    snippet: String,
}
impl Find {
    pub(super) fn index(&self) -> Option<usize> {
        self.hits.get(self.cursor).map(|p| p.0)
    }
}

fn excerpt(text: &str, needle: &str) -> Option<String> {
    let needle = needle.trim();
    if needle.is_empty() {
        return None;
    }
    let offset = text
        .to_ascii_lowercase()
        .find(&needle.to_ascii_lowercase())?;
    let before = &text[..offset];
    let start = before.char_indices().rev().nth(12).map_or(0, |(i, _)| i);
    let line = text[start..].chars().take(68).collect::<String>();
    Some(format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        line.replace(['\r', '\n'], " "),
        if start + line.len() < text.len() {
            "…"
        } else {
            ""
        }
    ))
}
impl Workbench {
    pub(in crate::desk) fn find_in_chat_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        control("transcript-find")
            .debug_selector(|| "transcript-find".into())
            .child(icon(Icon::Find, colors().subtle))
            .tooltip(|w, cx| {
                gpui_kit::component::tooltip::Tooltip::new("查找当前会话正文  Ctrl Shift F")
                    .build(w, cx)
            })
            .on_click(cx.listener(|app, _, w, cx| app.find_in_chat(w, cx)))
    }
    pub(in crate::desk) fn find_in_chat(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Chat || self.read_denied || self.input.read(cx).is_composing() {
            return;
        }
        if let Some(f) = &self.chat_panels.transcript.find {
            f.field.update(cx, |s, cx| s.focus(w, cx));
            return;
        }
        let field = cx.new(|cx| InputState::new(w, cx).placeholder("查找会话正文"));
        cx.subscribe_in(&field, w, |app, field, event: &InputEvent, _, cx| {
            if !app
                .chat_panels
                .transcript
                .find
                .as_ref()
                .is_some_and(|f| &f.field == field)
                || field.read(cx).is_composing()
            {
                return;
            }
            match event {
                InputEvent::Change => app.step_match(0, cx),
                InputEvent::PressEnter { shift, .. } => {
                    app.step_match(if *shift { -1 } else { 1 }, cx)
                }
                _ => {}
            }
        })
        .detach();
        field.update(cx, |s, cx| s.focus(w, cx));
        self.chat_panels.transcript.find = Some(Find {
            field,
            hits: vec![],
            cursor: 0,
            snippet: String::new(),
        });
        cx.notify()
    }
    fn step_match(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.page != Page::Chat || self.read_denied {
            return;
        }
        let state = &mut self.chat_panels.transcript;
        let Some(f) = &mut state.find else { return };
        let query = f.field.read(cx).value();
        let mut hits = Vec::new();
        let mut snippets = Vec::new();
        for &(i, row) in state.rows.borrow().iter() {
            let Some(m) = self.shown.messages.get(i) else {
                continue;
            };
            let text = if self.chat_details {
                &m.text
            } else if m.user {
                request_text(&m.text)
            } else {
                reply_text(m.actor.as_deref(), &m.text)
            };
            if let Some(snippet) = excerpt(text, &query) {
                hits.push((i, row));
                snippets.push(snippet);
            }
        }
        f.cursor = if hits.is_empty() || delta == 0 {
            0
        } else {
            (f.cursor as isize + delta).rem_euclid(hits.len() as isize) as usize
        };
        f.hits = hits;
        f.snippet = snippets.get(f.cursor).cloned().unwrap_or_default();
        if let Some((_, row)) = f.hits.get(f.cursor) {
            self.follow_latest = false;
            self.history.scroll_to_top_of_item(*row);
        }
        cx.notify();
    }
    fn close_body_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.chat_panels.transcript.find = None;
        self.input.update(cx, |s, cx| s.focus(w, cx));
        cx.notify();
    }
    pub(in crate::desk::ui::chat) fn transcript_search(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.read_denied {
            return None;
        }
        let f = self.chat_panels.transcript.find.as_ref()?;
        let count = if f.hits.is_empty() {
            "0".to_string()
        } else {
            format!("{} / {}", f.cursor + 1, f.hits.len())
        };
        let mut bar = row()
            .flex_none()
            .gap_1()
            .child(div().flex_1().min_w_0().child(Input::new(&f.field)))
            .child(caption(count));
        for (d, id, svg) in [
            (-1, "previous-hit", Icon::Left),
            (1, "next-hit", Icon::Right),
        ] {
            bar = bar.child(
                control(id)
                    .px_1()
                    .child(icon(svg, colors().muted))
                    .on_click(cx.listener(move |app, _, _, cx| app.step_match(d, cx))),
            );
        }
        let field = f.field.clone();
        let mut panel = column()
            .flex_none()
            .py_1()
            .gap_1()
            .capture_key_down(cx.listener(move |app, e: &gpui_kit::KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" && !field.read(cx).is_composing() {
                    cx.stop_propagation();
                    app.close_body_find(w, cx);
                }
            }))
            .child(
                bar.child(
                    control("close-transcript-find")
                        .px_1()
                        .child(icon(Icon::Close, colors().muted))
                        .on_click(cx.listener(|app, _, w, cx| app.close_body_find(w, cx))),
                ),
            );
        if !f.snippet.is_empty() {
            panel = panel.child(
                caption(f.snippet.clone())
                    .truncate()
                    .text_color(rgb(colors().subtle)),
            )
        }
        Some(panel)
    }
}

#[test]
fn excerpt_skips_blank_queries_and_respects_utf8() {
    assert_eq!(excerpt("任意😀", "  "), None);
    assert_eq!(excerpt("字幕 A\nB", "a\nb").as_deref(), Some("字幕 A B"));
    assert!(
        excerpt(&("🎬".repeat(20) + "潮汐"), "潮汐")
            .unwrap()
            .starts_with('…')
    );
}
