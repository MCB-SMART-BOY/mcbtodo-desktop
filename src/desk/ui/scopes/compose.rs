//! Editing commands make a single native undo step in the same UTF-8 buffer.
use super::*;
use crate::icons::icon_at;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    ClipboardEntry,
    component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp},
};
use std::ops::Range;

#[derive(Clone, Copy)]
enum Format {
    Toggle,
    Page(usize),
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
    values.sort_by_key(|name| !name.to_lowercase().starts_with(&filter));
    values
}

fn tool(id: &'static str, kind: Icon, hint: String) -> Stateful<Div> {
    control(id)
        .flex_none()
        .size(px(28.))
        .px_0()
        .rounded(px(5.))
        .aria_label(hint.clone())
        .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
        .child(icon_at(kind, colors().subtle, 16.))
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
        let titles = self.room.library.link_titles(env, self.shown.scope)?;
        let values = if let Some((doc, filter)) = typed.split_once('#') {
            let targets = if doc.is_empty() {
                prose::outline_of(&edit.text(cx), true).targets()
            } else {
                let [id] = titles.get(doc)?.as_slice() else {
                    return None;
                };
                let revision = env.resources.iter().find(|r| r.id == *id)?.revision;
                self.room
                    .library
                    .anchors(*id, revision)
                    .iter()
                    .filter(|anchor| *anchor != doc)
                    .cloned()
                    .collect()
            };
            choices(targets, filter)
                .into_iter()
                .map(|anchor| format!("{doc}#{anchor}"))
                .collect()
        } else {
            choices(
                titles
                    .into_iter()
                    .filter(|(title, ids)| ids.len() == 1 && !title.contains('#'))
                    .map(|(title, _)| title.to_owned())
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
            Format::Page(page) => {
                edit.tool_page = Some((!range.is_empty(), page));
                edit.field.update(cx, |s, cx| s.focus(w, cx));
            }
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
        let all = [
            ("粗体", Icon::Bold, Wrap("**", "**")),
            ("斜体", Icon::Italic, Wrap("*", "*")),
            ("高亮", Icon::Marker, Wrap("==", "==")),
            ("删除线", Icon::Strike, Wrap("~~", "~~")),
            ("双链", Icon::Link, Wrap("[[", "]]")),
            ("清单", Icon::Checklist, Wrap("- [ ] ", "")),
            ("附件", Icon::Paperclip, Wrap("![[", "]]")),
            ("图片", Icon::Picture, Picture),
            ("行内公式", Icon::InlineMath, Wrap("$", "$")),
            ("独立公式", Icon::Equation, Wrap("$$\n", "\n$$")),
            (
                "代码块",
                Icon::Code,
                Wrap("\x60\x60\x60\n", "\n\x60\x60\x60"),
            ),
            (
                "表格",
                Icon::Table,
                Wrap("| 名称 | 内容 |\n| --- | --- |\n| ", " |  |\n"),
            ),
        ];
        let slots = if width >= 365. {
            6
        } else if width >= 260. {
            3
        } else if width >= 215. {
            2
        } else {
            1
        };
        let pages = all.len().div_ceil(slots);
        let selected = !edit.field.read(cx).selected_range().is_empty();
        let page = edit
            .tool_page
            .filter(|(selection, _)| *selection == selected)
            .map_or(usize::from(selected), |(_, page)| page.min(pages));
        let next = (page + 1) % (pages + 1);
        let primary = [all[4], all[6], all[7], all[11]];
        let visible = if page == 0 {
            &primary[..slots.min(primary.len())]
        } else {
            &all[(page - 1) * slots..page * slots]
        };
        let mut triggers = [None; 6];
        let opener = if page == 0 {
            "展开格式工具"
        } else {
            "收起格式工具"
        };
        tools = tools.child(
            tool(
                "note-format",
                Icon::TextFormat,
                format!("{opener}    Ctrl+."),
            )
            .when(page != 0, |b| b.bg(rgb(colors().hover)))
            .on_click(
                cx.listener(move |a, _, w, cx| a.format_note(Page(usize::from(page == 0)), w, cx)),
            ),
        );
        for (i, &(label, glyph, op)) in visible.iter().enumerate() {
            if i == 0 || i == 4 {
                tools = tools.child(
                    div()
                        .flex_none()
                        .mx(px(4.))
                        .w(px(1.))
                        .h(px(13.))
                        .bg(rgb(colors().rule)),
                );
            }
            triggers[i] = Some(op);
            let hint = match glyph {
                Icon::Bold => "粗体    Ctrl+B".to_owned(),
                Icon::Italic => "斜体    Ctrl+I".to_owned(),
                Icon::Marker => "高亮    Ctrl+Shift+M".to_owned(),
                Icon::Picture => "从剪贴板插入 PNG 图片".to_owned(),
                Icon::Paperclip => "添加库内附件".to_owned(),
                _ => format!("{label}    Alt+{}", i + 1),
            };
            tools = tools.child(
                tool(label, glyph, hint)
                    .on_click(cx.listener(move |a, _, w, cx| a.format_note(op, w, cx))),
            );
        }
        if page != 0 {
            let hint = if next == 0 {
                "返回常用工具".to_string()
            } else {
                format!("更多格式 · 第 {next}/{pages} 组")
            };
            tools = tools.child(
                tool(
                    "note-more",
                    if next == 0 { Icon::Left } else { Icon::More },
                    format!("{hint}    Ctrl+."),
                )
                .on_click(cx.listener(move |a, _, w, cx| a.format_note(Page(next), w, cx))),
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
            .capture_key_down(cx.listener(move |a, e: &gpui_kit::KeyDownEvent, w, cx| {
                let m = &e.keystroke.modifiers;
                if a.room.composing(cx) {
                    return;
                }
                if m.alt
                    && !m.control
                    && !m.shift
                    && !m.platform
                    && let Ok(number) = e.keystroke.key.parse::<usize>()
                    && (1..=slots).contains(&number)
                    && let Some(op) = triggers[number - 1]
                {
                    cx.stop_propagation();
                    a.format_note(op, w, cx);
                    return;
                }
                if !(m.control || m.platform) || m.alt {
                    return;
                }
                let cmd = match e.keystroke.key.as_str() {
                    "b" => Wrap("**", "**"),
                    "i" => Wrap("*", "*"),
                    "e" => Toggle,
                    "." | "period" => Page(next),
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
                    .gap(px(4.))
                    .mb(px(8.))
                    .child(tools)
                    .child(segments().border_0().gap_0().p(px(2.)).children(
                        [("实时", false), ("源码", true)].map(|(label, source)| {
                            segment(label, edit.source_mode == source, 40.)
                                .h(px(23.))
                                .text_size(px(12.))
                                .aria_label(format!("{label} · Ctrl+E"))
                                .tooltip(move |w, cx| {
                                    Tooltip::new(format!("切换到{label}    Ctrl+E")).build(w, cx)
                                })
                                .when(edit.source_mode == source, |b| {
                                    b.bg(rgb(colors().panel)).text_color(rgb(colors().text))
                                })
                                .on_click(cx.listener(move |a, _, w, cx| {
                                    if a.room
                                        .editor
                                        .as_ref()
                                        .is_some_and(|e| e.source_mode != source)
                                    {
                                        a.format_note(Toggle, w, cx);
                                    }
                                }))
                        }),
                    )),
            );
        if let Some(menu) = self.completions(edit, cx) {
            let mut list = row()
                .flex_none()
                .min_w_0()
                .gap(px(3.))
                .p(px(3.))
                .my_1()
                .rounded(px(7.))
                .bg(rgb(colors().soft));
            let count = menu.values.len();
            let size = if width < 420. { 1 } else { 3 };
            let first = (menu.selected / size) * size;
            for (i, name) in menu.values.into_iter().enumerate().skip(first).take(size) {
                list = list.child(
                    control(("note-complete", i))
                        .flex_1()
                        .min_w_0()
                        .h(px(28.))
                        .px(px(7.))
                        .gap(px(6.))
                        .justify_start()
                        .text_size(px(13.))
                        .when(i == menu.selected, |b| {
                            b.bg(rgb(colors().panel))
                                .text_color(rgb(colors().text))
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .child(icon_at(
                            if name.contains('#') {
                                Icon::Link
                            } else {
                                Icon::File
                            },
                            colors().muted,
                            14.,
                        ))
                        .tooltip({
                            let name = name.clone();
                            move |w, cx| Tooltip::new(name.clone()).build(w, cx)
                        })
                        .child(div().min_w_0().truncate().child(name.clone()))
                        .on_click(cx.listener(move |a, _, w, cx| {
                            a.pick_link(Pick::Clicked(name.clone()), w, cx)
                        })),
                );
            }
            let list = list.child(
                caption(format!("{} / {count}   ↵", menu.selected + 1))
                    .flex_none()
                    .text_size(px(11.))
                    .mx_1(),
            );
            // Dock against the nearest edge of the input. A candidate must not cover
            // composition text, steal the field focus or keep the caret off-screen.
            let field = edit.field.read(cx);
            let near_top = field
                .prepaint_caret_geometry()
                .is_none_or(|g| g.cursor_bounds().top() <= field.input_bounds().center().y);
            root = if near_top {
                root.child(list).child(editor)
            } else {
                root.child(editor).child(list)
            };
            root = root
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
        } else {
            root = root.child(editor);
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
