//! Editing commands make a single native undo step in the same UTF-8 buffer.
use super::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ClipboardEntry,
    component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp},
};
use std::ops::Range;

#[derive(Clone, Copy)]
enum Format {
    Toggle,
    Wrap(&'static str, &'static str),
    Picture,
}
enum Pick {
    Step(isize),
    Accept,
    Clicked(String),
    Dismiss,
}

struct Candidates {
    range: Range<usize>,
    values: Vec<String>,
    selected: usize,
}

fn query(text: &str, caret: usize) -> Option<(Range<usize>, &str)> {
    let before = text.get(..caret)?;
    let row = before.rsplit('\n').next()?;
    let (prefix, typed) = row.rsplit_once("[[")?;
    if typed.contains(['[', ']', '|'])
        || typed.len() > 512
        || prefix.ends_with('\\')
        || prefix.matches('\x60').count() % 2 != 0
    {
        return None;
    }
    let end = if text.get(caret..)?.starts_with("]]") {
        caret + 2
    } else {
        caret
    };
    Some((caret - typed.len()..end, typed))
}

fn choices(mut names: Vec<String>, filter: &str) -> Vec<String> {
    let filter = filter.to_lowercase();
    names.retain(|s| {
        !s.is_empty()
            && s.len() <= 512
            && !s.contains(['[', ']', '|', '\n', '\r'])
            && s.to_lowercase().contains(&filter)
    });
    names.sort();
    // Never complete an ambiguous name silently.
    let mut index = 0;
    let mut values = Vec::new();
    while let Some(name) = names.get(index) {
        let count = names[index..].iter().take_while(|v| *v == name).count();
        if count == 1 {
            values.push(name.clone());
        }
        index += count;
    }
    values
}

impl Workbench {
    fn completions(&self, edit: &Editor, cx: &App) -> Option<Candidates> {
        let field = edit.field.read(cx);
        let selected = edit.completion?;
        if field.is_composing()
            || !field.selected_range().is_empty()
            || self.read_denied
            || self.offline.is_some()
            || self.sending
        {
            return None;
        }
        let text = field.value();
        let (range, typed) = query(&text, field.cursor())?;
        let env = self.room.visible_env(&self.shown)?;
        if edit.scope != self.shown.scope || !edit.source.accepts(&edit.base, env, edit.scope) {
            return None;
        }
        let titles = self.resource_titles();
        let values = if let Some((doc, filter)) = typed.split_once('#') {
            let targets = if doc.is_empty() {
                prose::outline_of(&edit.text(cx), true).targets()
            } else {
                let mut matches = titles.iter().filter(|(_, title)| title == doc);
                let (id, _) = matches.next()?;
                if matches.next().is_some() {
                    return None;
                }
                let revision = env.resources.iter().find(|r| r.id == *id)?.revision;
                self.room.library.anchors(*id, revision).to_owned()
            };
            choices(targets, filter)
                .into_iter()
                .map(|anchor| format!("{doc}#{anchor}"))
                .collect()
        } else {
            choices(
                titles
                    .into_iter()
                    .map(|(_, name)| name)
                    .filter(|s| !s.contains('#'))
                    .collect(),
                typed,
            )
        };
        if values.is_empty() {
            return None;
        }
        Some(Candidates {
            range,
            selected: selected.min(values.len() - 1),
            values,
        })
    }
    fn pick_link(&mut self, which: Pick, w: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self
            .room
            .editor
            .as_ref()
            .and_then(|e| self.completions(e, cx))
        else {
            return;
        };
        let Some(edit) = self.room.editor.as_mut() else {
            return;
        };
        cx.stop_propagation();
        match which {
            Pick::Step(by) => {
                edit.completion = Some(
                    (menu.selected as isize + by).rem_euclid(menu.values.len() as isize) as usize,
                );
            }
            Pick::Dismiss => edit.completion = None,
            Pick::Accept | Pick::Clicked(_) => {
                let value = if let Pick::Clicked(s) = which {
                    if !menu.values.contains(&s) {
                        return;
                    }
                    s
                } else {
                    menu.values[menu.selected].clone()
                };
                edit.replace(menu.range, &format!("{value}]]"), 0, w, cx);
            }
        }
        cx.notify();
    }
    fn format_note(&mut self, op: Format, w: &mut Window, cx: &mut Context<Self>) {
        if self.room.composing(cx)
            || !self.can_write()
            || self.sending
            || self.read_denied
            || self.offline.is_some()
        {
            return;
        }
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        let Some(edit) = self.room.editor.as_ref() else {
            return;
        };
        if edit.scope != self.shown.scope || !edit.source.accepts(&edit.base, env, edit.scope) {
            return;
        }
        let Some(edit) = self.room.editor.as_mut() else {
            return;
        };
        let field = edit.field.read(cx);
        let range = field.selected_range();
        match op {
            Format::Toggle => {
                edit.source_mode ^= true;
                edit.field.update(cx, |s, cx| s.focus(w, cx));
            }
            Format::Wrap(left, right) => {
                let (selection, value, back) = wrap(&field.value(), range, left, right);
                edit.replace(selection, &value, back, w, cx);
            }
            Format::Picture => {
                let png = cx.read_from_clipboard().and_then(|data| {
                    data.entries().iter().find_map(|entry| {
                        let ClipboardEntry::Image(image) = entry else {
                            return None;
                        };
                        prose::image_markup(&image.bytes)
                    })
                });
                if let Some(png) = png {
                    edit.replace(range, &png, 0, w, cx);
                } else {
                    self.error = Some(
                        "请先复制 PNG 图片，最大 192 KiB、约 200 万像素。不会读取文件路径。".into(),
                    );
                }
            }
        }
        cx.notify();
    }

    pub(super) fn markdown_editor(
        &self,
        edit: &Editor,
        width: f32,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        use Format::*;
        let mut tools = row()
            .id("note-tools")
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .gap(px(2.));
        for (label, op) in [
            ("粗体", Wrap("**", "**")),
            ("斜体", Wrap("*", "*")),
            ("高亮", Wrap("==", "==")),
            ("双链", Wrap("[[", "]]")),
            ("附件", Wrap("![[", "]]")),
            ("图片", Picture),
            ("清单", Wrap("- [ ] ", "")),
            ("删除线", Wrap("~~", "~~")),
            ("行内公式", Wrap("$", "$")),
            ("公式块", Wrap("$$\n", "\n$$")),
            ("代码块", Wrap("\x60\x60\x60\n", "\n\x60\x60\x60")),
            (
                "表格",
                Wrap("| 名称 | 内容 |\n| --- | --- |\n| ", " |  |\n"),
            ),
        ] {
            tools = tools.child(
                control(label)
                    .flex_none()
                    .text_size(px(12.))
                    .child(label)
                    .on_click(cx.listener(move |a, _, w, cx| a.format_note(op, w, cx))),
            );
        }
        let editor = if edit.source_mode {
            column().flex_1().overflow_hidden().child(
                Textarea::new(&edit.field)
                    .aria_label(name)
                    .appearance(false)
                    .disabled(!self.can_write())
                    .text_size(px(14.))
                    .line_height(px(28.))
                    .h(gpui_kit::relative(1.)),
            )
        } else {
            self.live_editor(edit, width, cx)
        };
        let mut root = column()
            .flex_1()
            .w_full()
            .capture_key_down(cx.listener(|a, e: &gpui_kit::KeyDownEvent, w, cx| {
                let m = &e.keystroke.modifiers;
                if !(m.control || m.platform) || m.alt || a.room.composing(cx) {
                    return;
                }
                let cmd = match e.keystroke.key.as_str() {
                    "b" => Wrap("**", "**"),
                    "i" => Wrap("*", "*"),
                    "e" => Toggle,
                    "m" if m.shift => Wrap("==", "=="),
                    _ => return,
                };
                cx.stop_propagation();
                a.format_note(cmd, w, cx)
            }))
            .child(
                row()
                    .flex_none()
                    .min_w_0()
                    .border_b_1()
                    .border_color(rgb(colors().border))
                    .child(tools)
                    .children([("实时", false), ("源码", true)].map(|(label, source)| {
                        control(label)
                            .flex_none()
                            .aria_label(format!("{label} · Ctrl+E"))
                            .when(edit.source_mode == source, |b| {
                                b.bg(rgb(colors().select)).text_color(rgb(colors().accent))
                            })
                            .child(label)
                            .on_click(cx.listener(move |a, _, w, cx| {
                                if a.room
                                    .editor
                                    .as_ref()
                                    .is_some_and(|e| e.source_mode != source)
                                {
                                    a.format_note(Toggle, w, cx);
                                }
                            }))
                    })),
            )
            .child(editor);
        if let Some(menu) = self.completions(edit, cx) {
            let mut list = row().flex_none().min_w_0().gap(px(4.)).py_1();
            let count = menu.values.len();
            let size = if width < 420. { 1 } else { 3 };
            let first = (menu.selected / size) * size;
            for (i, name) in menu.values.into_iter().enumerate().skip(first).take(size) {
                list = list.child(
                    control(("note-complete", i))
                        .flex_1()
                        .min_w_0()
                        .when(i == menu.selected, |b| {
                            b.bg(rgb(colors().select)).text_color(rgb(colors().accent))
                        })
                        .child(div().min_w_0().truncate().child(name.clone()))
                        .on_click(cx.listener(move |a, _, w, cx| {
                            a.pick_link(Pick::Clicked(name.clone()), w, cx)
                        })),
                );
            }
            root = root
                .child(list.child(caption(format!("↑ ↓  {} / {count}   ↵", menu.selected + 1))))
                .capture_action(
                    cx.listener(|a, _: &MoveUp, w, cx| a.pick_link(Pick::Step(-1), w, cx)),
                )
                .capture_action(
                    cx.listener(|a, _: &MoveDown, w, cx| a.pick_link(Pick::Step(1), w, cx)),
                )
                .capture_action(
                    cx.listener(|a, _: &IndentInline, w, cx| a.pick_link(Pick::Accept, w, cx)),
                )
                .capture_action(cx.listener(|a, _: &Enter, w, cx| a.pick_link(Pick::Accept, w, cx)))
                .capture_action(
                    cx.listener(|a, _: &Escape, w, cx| a.pick_link(Pick::Dismiss, w, cx)),
                );
        }
        root
    }
}

impl Editor {
    fn replace(
        &mut self,
        range: Range<usize>,
        value: &str,
        back: usize,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        let caret = range.start + value.len() - back;
        self.field.update(cx, |s, cx| {
            s.set_selected_range(range, cx);
            s.replace(value.to_owned(), w, cx);
            s.set_selected_range(caret..caret, cx);
            s.focus(w, cx);
        });
        self.completion = Some(0);
        self.discard = false;
    }
}

fn wrap(text: &str, range: Range<usize>, left: &str, right: &str) -> (Range<usize>, String, usize) {
    let chosen = &text[range.clone()];
    if left == right && text[..range.start].ends_with(left) && text[range.end..].starts_with(right)
    {
        return (
            range.start - left.len()..range.end + right.len(),
            chosen.into(),
            0,
        );
    }
    let back = if range.is_empty() { right.len() } else { 0 };
    (range, format!("{left}{chosen}{right}"), back)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn completion_replaces_only_the_target_and_existing_closers() {
        let text = "旧\r\n新[[映]]后";
        let (r, q) = query(text, 13).unwrap();
        assert_eq!(q, "映");
        assert_eq!(&text[r], "映]]");
        assert!(query("[[x|", 4).is_none());
        assert!(query("\\[[", 3).is_none());
        assert_eq!(
            choices(["同名", "同名", "可选"].map(String::from).to_vec(), ""),
            ["可选"]
        );
    }
    #[test]
    fn formats_only_selected_utf8_and_unwraps_without_reserializing() {
        assert_eq!(wrap("**日**\r\n", 2..5, "**", "**"), (0..7, "日".into(), 0));
        assert_eq!(wrap("中字", 3..3, "[[", "]]"), (3..3, "[[]]".into(), 2));
    }
}
