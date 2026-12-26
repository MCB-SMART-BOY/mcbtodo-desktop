use super::*;
use gpui_kit::base::text::{TextView, TextViewStyle};

const INDEX_LINKS: usize = 96;
const MAX_TITLE_BYTES: usize = 512;
const OUTLINE_LIMIT: usize = 128;

#[derive(Default)]
pub(super) struct Outline {
    pub(super) lines: usize,
    pub(super) headings: BTreeMap<usize, (usize, String)>,
    mentions: BTreeSet<usize>,
    quotes: BTreeSet<usize>,
    checks: BTreeMap<usize, bool>,
    pub(super) links: Vec<String>,
    pub(super) partial: bool,
}
fn checklist(line: &str) -> Option<bool> {
    let trimmed = line.trim_start();
    let mark = trimmed
        .strip_prefix("- [")
        .or_else(|| trimmed.strip_prefix("* ["))?;
    if mark.starts_with(" ] ") {
        Some(false)
    } else if mark.starts_with("x] ") || mark.starts_with("X] ") {
        Some(true)
    } else {
        None
    }
}
fn toggle(text: &str, index: usize) -> Option<String> {
    let mut offset = 0;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        if n == index {
            let checked = checklist(line)?;
            let start = offset + line.len() - line.trim_start().len() + 3;
            let mut next = text.to_owned();
            next.replace_range(start..start + 1, if checked { " " } else { "x" });
            return Some(next);
        }
        offset += line.len();
    }
    None
}

// Reuse one parser for the inspector and the reading surface. Ranges are
// byte offsets into the original line, including the surrounding brackets.
fn wiki_links(line: &str) -> impl Iterator<Item = (std::ops::Range<usize>, &str)> {
    let mut cursor = 0;
    line.split('`').enumerate().flat_map(move |(n, part)| {
        let base = cursor;
        cursor += part.len() + 1;
        let mut end = base;
        part.split_inclusive("]]").filter_map(move |segment| {
            end += segment.len();
            if n % 2 != 0 {
                return None;
            }
            let (_, raw) = segment.strip_suffix("]]")?.rsplit_once("[[")?;
            let name = raw.trim();
            (!name.is_empty()).then_some((end - raw.len() - 4..end, name))
        })
    })
}

pub(super) type Titles<'a> = BTreeMap<&'a str, Vec<Id>>;
pub(super) fn titles<'a>(env: &'a Environment, docs: &[Id]) -> Titles<'a> {
    let mut result = Titles::new();
    for &id in docs {
        if let Some(name) = env.labels.get(&id) {
            result.entry(name).or_default().push(id);
        }
    }
    result
}

// Only emit links to unambiguous, visible documents. Everything else,
// including raw Markdown images, is literal text in this reading view.
fn linked_line(value: &str, titles: &Titles) -> Option<String> {
    fn literal(s: &str, out: &mut String) {
        for ch in s.chars() {
            if ch.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(ch);
        }
    }
    let mut text = String::new();
    let mut rest = 0;
    for (range, name) in wiki_links(value) {
        let Some([id]) = titles.get(name).map(Vec::as_slice) else {
            continue;
        };
        if name.len() > MAX_TITLE_BYTES {
            continue;
        }
        literal(&value[rest..range.start], &mut text);
        text.push('[');
        literal(name, &mut text);
        text.push_str(&format!("](#doc-{id})"));
        rest = range.end;
    }
    if rest == 0 {
        return None;
    }
    literal(&value[rest..], &mut text);
    Some(text)
}

pub(super) fn outline_of(text: &str, markdown: bool) -> Outline {
    let mut model = Outline {
        lines: text.lines().count(),
        ..Default::default()
    };
    if !markdown {
        return model;
    }
    let mut fence: Option<(char, usize)> = None;
    let mut known = BTreeSet::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        // Fences may be longer than three characters. An information string
        // or a shorter run inside the example does not end the literal block.
        if let Some((kind, length)) = fence {
            let tail = trimmed.trim_start_matches(kind);
            if trimmed.len() - tail.len() >= length && tail.trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if let Some(kind @ ('`' | '~')) = trimmed.chars().next() {
            let tail = trimmed.trim_start_matches(kind);
            let length = trimmed.len() - tail.len();
            if length >= 3 && (kind != '`' || !tail.contains('`')) {
                fence = Some((kind, length));
                continue;
            }
        }
        if let Some((prefix, heading)) = trimmed.split_once(' ')
            && (1..=6).contains(&prefix.len())
            && prefix.bytes().all(|b| b == b'#')
            && !heading.trim().is_empty()
        {
            model
                .headings
                .insert(index, (prefix.len(), heading.trim().to_owned()));
        }
        if line.starts_with("> ") {
            model.quotes.insert(index);
        }
        if let Some(value) = checklist(line) {
            model.checks.insert(index, value);
        }
        for (_, title) in wiki_links(line) {
            if title.len() > MAX_TITLE_BYTES
                || (known.len() >= INDEX_LINKS && !known.contains(title))
            {
                model.partial = true;
            } else {
                model.mentions.insert(index);
                if known.insert(title) {
                    model.links.push(title.to_owned());
                }
            }
        }
    }
    model
}
pub(super) fn section(name: &str) -> Div {
    caption(name)
        .mt(px(18.))
        .pt(px(18.))
        .mb_2()
        .border_t_1()
        .border_color(rgb(colors().rule))
        .flex_none()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(colors().text))
}
fn action_row(id: impl Into<ElementId>, name: impl Into<String>) -> Stateful<Div> {
    control(id)
        .px(px(3.))
        .text_size(px(12.))
        .justify_start()
        .w_full()
        .min_w_0()
        .child(div().min_w_0().flex_1().truncate().child(name.into()))
}

impl Workbench {
    pub(super) fn document_line(
        &self,
        index: usize,
        line: &str,
        titles: &Titles,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let model = &self.room.library.current_index;
        let mut value = line;
        let mut part = div().flex_none().min_w_0().w_full();
        if let Some((level, heading)) = model.headings.get(&index) {
            if index == 0 && *level == 1 {
                return part;
            }
            value = heading;
            part = part
                .mt(px(27.))
                .mb(px(10.))
                .text_size(px(if *level < 3 { 18. } else { 16. }))
                .font_weight(FontWeight::SEMIBOLD);
        } else if let Some(checked) = model.checks.get(&index) {
            let checked = checklist(line).unwrap_or(*checked);
            value = &line.trim_start()[6..];
            let check = div()
                .size(px(13.))
                .rounded(px(2.))
                .border_1()
                .border_color(rgb(colors().muted))
                .flex()
                .items_center()
                .justify_center();
            let check = if checked {
                check
                    .bg(rgb(colors().text))
                    .border_color(rgb(colors().text))
                    .child(crate::icons::icon_at(Icon::Check, colors().panel, 11.))
            } else {
                check
            };
            part = part.flex().items_center().min_h(px(34.)).gap(px(10.));
            if editable && let Some(&(id, revision, _)) = self.room.opened.as_ref() {
                let tick = control(("document-checkbox", index))
                    .px_0()
                    .w(px(16.))
                    .h(px(28.))
                    .child(check)
                    .aria_label("修改清单，不改变工作状态")
                    .on_click(cx.listener(move |a, _, w, cx| {
                        if a.room.document != Some(id) || a.sending {
                            return;
                        }
                        let Some(source) = a.source_text(id, revision) else {
                            return;
                        };
                        let source = match &a.room.editor {
                            Some(Editor {
                                document: DocumentEdit::Checklist(pending),
                                ..
                            }) => pending,
                            Some(_) => return,
                            None => source,
                        };
                        let Some(next) = toggle(source, index) else {
                            return;
                        };
                        if a.room.editor.is_none() {
                            a.edit_object(Operation::Revise(id), w, cx);
                        }
                        if let Some(editor) = &mut a.room.editor {
                            if next == editor.initial {
                                a.room.editor = None;
                            } else {
                                editor.document = DocumentEdit::Checklist(next);
                                editor.discard = false;
                            }
                            w.focus(&a.focus, cx);
                            a.error = None;
                            cx.notify();
                        }
                    }));
                part = part.child(tick);
            } else {
                part = part.child(div().w(px(16.)).opacity(0.58).child(check));
            }
            if checked {
                part = part.text_color(rgb(colors().muted)).line_through();
            }
        } else if line.trim().is_empty() {
            // Adjacent headings and quotations supply their own margins.
            if model.headings.contains_key(&(index + 1))
                || model.quotes.contains(&(index + 1))
                || (index > 0 && model.quotes.contains(&(index - 1)))
            {
                return part;
            }
            return part.h(px(10.));
        } else if model.quotes.contains(&index)
            && let Some(quote) = value.strip_prefix("> ")
        {
            part = part
                .border_l_2()
                .border_color(rgb(colors().muted))
                .px(px(16.))
                .py(px(6.))
                .mt(px(17.))
                .mb(px(
                    if model.headings.contains_key(&(index + 1))
                        || model.headings.contains_key(&(index + 2))
                    {
                        0.
                    } else {
                        17.
                    },
                ))
                .line_height(px(26.6))
                .text_color(rgb(colors().subtle));
            value = quote;
        }
        if model.mentions.contains(&index)
            && let Some(text) = linked_line(value, titles)
            && let Some(&(doc, rev, _)) = self.room.opened.as_ref()
        {
            let owner = cx.weak_entity();
            let palette = colors();
            let style = TextViewStyle::default()
                .with_foreground(
                    rgb(if model.quotes.contains(&index) {
                        palette.subtle
                    } else {
                        palette.text
                    })
                    .into(),
                )
                .with_link(rgb(palette.accent).into())
                .with_link_hover(rgb(palette.accent).into())
                .with_selection(rgb(palette.select).into());
            let linked = TextView::markdown(("linked-passage", index), text)
                .markdown_raw_html(false)
                .style(style)
                .link(|link, _| link.url.starts_with("#doc-").then(|| link.clone()))
                .on_link_click(move |url, _, w, cx| {
                    let Some(id) = url.strip_prefix("#doc-").and_then(|s| s.parse::<Id>().ok())
                    else {
                        return;
                    };
                    let _ = owner.update(cx, |app, cx| {
                        let Some(env) = app.room.visible_env(&app.shown) else {
                            return;
                        };
                        if app.room.document != Some(doc)
                            || app.source_text(doc, rev).is_none()
                            || app.room.editing()
                            || !visible_entries(env, app.shown.scope).any(|item| item.id == id)
                        {
                            return;
                        }
                        app.open_resource(id, w, cx);
                    });
                })
                .w_full()
                .min_w_0()
                .text_size(px(14.))
                .line_height(px(28.));
            return part.child(div().min_w_0().flex_1().child(linked));
        }
        let selectable =
            SelectableText::new(("passage", index), value.to_owned()).document_order(index as u64);
        part.child(div().min_w_0().flex_1().child(selectable))
    }
    pub(super) fn link_target(
        &self,
        id: Id,
        label: String,
        key: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let glyph = if key.starts_with("outgoing-") {
            Icon::Link
        } else {
            Icon::File
        };
        control(key)
            .w_full()
            .px(px(3.))
            .gap(px(7.))
            .text_size(px(12.))
            .justify_start()
            .text_color(rgb(colors().subtle))
            .child(crate::icons::icon_at(glyph, colors().muted, 14.))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .on_click(cx.listener(move |a, _, w, cx| {
                if a.room.is_resource_map() {
                    a.select_map_node(id, w, cx);
                } else {
                    a.open_resource(id, w, cx);
                }
                a.room.library.inspector.overlay = false;
            }))
    }
    pub(super) fn link_limit(&self, group: usize, id: Id, total: usize) -> usize {
        if self.room.library.inspector.expanded[group] == Some(id) {
            total
        } else {
            total.min(4)
        }
    }
    pub(super) fn more_links(
        &self,
        group: usize,
        id: Id,
        total: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Stateful<Div>> {
        if total <= 4 {
            return None;
        }
        let expanded = self.room.library.inspector.expanded[group] == Some(id);
        Some(
            control(format!("more-links-{group}"))
                .justify_start()
                .px_1()
                .text_color(rgb(colors().accent))
                .child(if expanded {
                    "收起".to_string()
                } else {
                    format!("展开其余 {} 项", total - 4)
                })
                .on_click(cx.listener(move |a, _, _, cx| {
                    if a.room.document == Some(id) {
                        a.room.library.inspector.expanded[group] = (!expanded).then_some(id);
                        cx.notify();
                    }
                })),
        )
    }
    fn outgoing(
        &self,
        env: &Environment,
        docs: &Titles,
        doc_id: Id,
        valid: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let lib = &self.room.library;
        let links = &lib.current_index.links;
        let mut result = column()
            .flex_none()
            .child(section(&format!("提及 {} · 有效出站 {valid}", links.len())));
        if lib.current_index.partial {
            result = result
                .child(caption("链接索引已达上限，请核对正文。").text_color(rgb(colors().amber)));
        }
        if links.is_empty() {
            return result.child(caption("暂无出站链接。"));
        }
        for (i, name) in links
            .iter()
            .take(self.link_limit(1, doc_id, links.len()))
            .enumerate()
        {
            let ids = docs.get(name.as_str()).map_or(&[][..], Vec::as_slice);
            if ids.is_empty() {
                result = result
                    .child(caption(format!("未解析 · {name}")).text_color(rgb(colors().amber)));
                if env.editable && self.offline.is_none() && !self.room.editing() {
                    let heading = name.clone();
                    result = result.child(
                        action_row(("create-link", i), "起草同名资料…").on_click(cx.listener(
                            move |a, _, w, cx| a.new_document(Some(heading.clone()), w, cx),
                        )),
                    );
                }
            } else {
                let ambiguous = ids.len() > 1;
                if ambiguous {
                    result = result.child(caption(format!("同名 · {name}，请选择")));
                }
                if ids.len() > 10 {
                    result = result.child(caption(format!(
                        "仅列前 10 篇，共 {} 篇，请在目录核对。",
                        ids.len()
                    )));
                }
                for &id in ids.iter().take(10) {
                    let title = if ambiguous {
                        format!("{name} · {}", short(id))
                    } else {
                        name.clone()
                    };
                    result =
                        result.child(self.link_target(id, title, format!("outgoing-{i}-{id}"), cx));
                }
            }
        }
        result.children(self.more_links(1, doc_id, links.len(), cx))
    }
    pub(super) fn document_info(
        &self,
        env: &Environment,
        references: &index::References,
        id: Id,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(doc) = env.resources.iter().find(|r| r.id == id) else {
            return column();
        };
        let mut info = column().flex_none();
        let lib = &self.room.library;
        let valid = references
            .edges
            .iter()
            .filter(|(source, _)| *source == id)
            .count();
        let mut connections = column().flex_none();
        if self
            .room
            .opened
            .as_ref()
            .is_some_and(|o| o.0 == id && o.1 == doc.revision)
        {
            connections = connections.child(self.outgoing(env, &references.titles, id, valid, cx));
        }
        connections = connections.child(self.backlinks(env, references, id, cx));
        let connections = if lib.map.is_some() {
            info = info.child(connections.mb_3());
            None
        } else {
            Some(connections)
        };
        {
            let mut header = row()
                .flex_none()
                .child(title("大纲").text_size(px(12.)).flex_1());
            if lib.map.is_some() {
                header = header.child(
                    control("read-selected")
                        .child("打开原文")
                        .on_click(cx.listener(move |a, _, w, cx| a.open_resource(id, w, cx))),
                );
            }
            info = info.child(header.mb_2());
            if lib.current_index.headings.is_empty() {
                info = info.child(caption("当前资料没有可用标题。"));
            }
            if lib.current_index.headings.len() > OUTLINE_LIMIT {
                info = info.child(caption(format!(
                    "仅列前 {OUTLINE_LIMIT} 个标题，全文可翻页查看。"
                )));
            }
            let headings = lib
                .current_index
                .headings
                .iter()
                .filter(|(n, (level, _))| {
                    !(**n == 0 && *level == 1 && lib.current_index.headings.len() > 1)
                })
                .take(OUTLINE_LIMIT);
            let count = headings.clone().count();
            for (&index, (level, heading)) in headings.take(self.link_limit(0, id, count)) {
                let revision = doc.revision;
                info = info.child(
                    action_row(("outline", index), format!("#   {heading}"))
                        .pl(px((level.saturating_sub(2).min(3) * 12 + 4) as f32))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            if a.room.document == Some(id)
                                && a.room.library.place.is_some_and(|p| p.revision == revision)
                            {
                                if a.room.is_resource_map() {
                                    a.remember();
                                    a.room.library.close_map();
                                    a.room.library.shelf.fix(id);
                                }
                                let lib = &mut a.room.library;
                                lib.inspector.overlay = false;
                                lib.go_to_line(index);
                                cx.notify();
                            }
                        })),
                );
            }
            info = info.children(self.more_links(0, id, count, cx));
        }
        let linked: BTreeSet<_> = env
            .relations
            .iter()
            .filter(|r| r.kind == RelationKind::Describes && r.target == id)
            .map(|r| r.source)
            .collect();
        let work: Vec<_> = env
            .items
            .iter()
            .filter(|item| linked.contains(&item.id))
            .collect();
        info = info.child(section(&format!("关联工作  {}", work.len())));
        for item in work.iter().take(self.link_limit(3, id, work.len())) {
            let work_id = item.id;
            info = info.child(
                action_row(format!("linked-work-{work_id}"), item.title.clone())
                    .child(
                        caption(inspect::work_status(item.status))
                            .text_size(px(11.))
                            .flex_none(),
                    )
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(move |a, _, w, cx| {
                        if a.shown.view.rows.iter().any(|r| r.item.id == work_id) {
                            a.inspect_journal_work(work_id, w, cx);
                        } else {
                            a.open_item(work_id, false, w, cx);
                        }
                    })),
            );
        }
        if work.is_empty() {
            info = info.child(caption("未关联工作"));
        }
        info = info.children(self.more_links(3, id, work.len(), cx));
        if let Some(links) = connections {
            info = info.child(links);
        }
        let property = |key: &str, value: String| {
            row()
                .h(px(32.))
                .flex_none()
                .text_size(px(12.))
                .child(caption(key).w(px(65.)).flex_none())
                .child(div().min_w_0().flex_1().truncate().child(value))
        };
        let members = env.members.iter().filter(|m| m.item == id).count();
        info = info
            .child(section("文档属性"))
            .child(property("归属", scope_caption(&self.shown, doc.home)))
            .child(
                control("document-collections")
                    .px_0()
                    .justify_start()
                    .gap_1()
                    .text_size(px(12.))
                    .child(caption("收录").w(px(65.)))
                    .child(format!("{members} 个范围"))
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(|a, _, _, cx| {
                        if !a.room.editing() {
                            a.room.library.menu = Some(Menu::Collections);
                            cx.notify();
                        }
                    })),
            )
            .child(property(
                "格式",
                directory::revision_label(&doc.media).to_owned(),
            ))
            .child(property("目录", self.document_group(id).to_owned()));
        let scope = self.shown.scope;
        let link = env
            .relations
            .iter()
            .find(|r| r.source == scope && r.target == id && r.kind == RelationKind::Describes);
        let shared = env.relations.iter().any(|r| {
            r.target == id
                && r.kind == RelationKind::Describes
                && env.scopes.iter().any(|s| s.id == r.source)
        });
        info = info.child(
            caption(if shared {
                "范围说明 · 持说明阅读权限的成员也可能看到。"
            } else {
                "收录或关联工作不会授予原文读取权限。"
            })
            .mt_2(),
        );
        if env.editable && self.offline.is_none() && !self.room.editing() {
            if let Some(link) = link {
                info = info.child(self.action(
                    "unlink",
                    "解除说明关联…",
                    ResourceEdit::Unlink { id: link.id },
                    cx,
                ));
            } else if doc.media == "text/markdown" && doc.home == scope {
                info = info.child(self.action(
                    "describe",
                    "关联为范围说明…",
                    ResourceEdit::Link {
                        item: scope,
                        resource: id,
                    },
                    cx,
                ));
            }
        }
        let rev = doc.revision;
        info.child(
            control("copy-document-id")
                .child("复制资料和当前修订编号")
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(format!(
                        "{id}\n{rev}"
                    )));
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn document_outline_ignores_fenced_examples_and_deduplicates_mentions() {
        let text = "# 总览\n## 阅读\n[[ 资料 ]]与[[资料]]\n~~~md\n## 示例\n[[隐藏]]\n- [ ] 例子\n~~~\n- [x] 结束\n";
        let index = outline_of(text, true);
        assert_eq!(index.headings.keys().copied().collect::<Vec<_>>(), [0, 1]);
        assert_eq!(index.links, ["资料"]);
        assert_eq!(index.checks, BTreeMap::from([(8, true)]));
        assert!(outline_of(text, false).headings.is_empty());
    }
    #[test]
    fn visible_links_preserve_prose_and_leave_ambiguous_names_and_code_alone() {
        let id = Id::new_v4();
        let titles = Titles::from([("海报", vec![id]), ("同名", vec![id, Id::new_v4()])]);
        let linked = linked_line("看[[海报]]与[[同名]]，再看[[海报]]。", &titles).unwrap();
        assert_eq!(linked.matches(&format!("[海报](#doc-{id})")).count(), 2);
        assert!(linked.contains("同名"));
        assert!(linked_line("\u{60}[[海报]]\u{60} [[同名]]", &titles).is_none());
        assert!(linked_line("[[未知]]", &titles).is_none());
        assert!(
            linked_line("![](file) [[海报]]", &titles)
                .unwrap()
                .starts_with(r"\!\[\]\(file\)")
        );
    }

    #[test]
    fn examples_stay_literal_until_a_valid_fence_closes() {
        for marker in ["~", "`"] {
            let f = marker.repeat(4);
            let sample = format!(
                "{f}md\n{0}\n- [ ] example\n{f}text\n[[example]]\n{f}{marker}  \n- [ ] real [[real]]",
                marker.repeat(3)
            );
            let model = outline_of(&sample, true);
            assert_eq!(model.checks, BTreeMap::from([(6, false)]));
            assert_eq!(model.links, ["real"]);
        }
    }

    #[test]
    fn repeated_links_do_not_consume_the_unique_title_budget() {
        let mut sample = (0..INDEX_LINKS)
            .map(|i| format!("[[{i}]]\n"))
            .collect::<String>();
        sample.push_str("[[0]]");
        let at_limit = outline_of(&sample, true);
        assert_eq!(at_limit.links.len(), INDEX_LINKS);
        assert!(at_limit.mentions.contains(&INDEX_LINKS));
        assert!(!at_limit.partial);
        sample.push_str("\n[[new]]\n[[0]]");
        let past_limit = outline_of(&sample, true);
        assert!(past_limit.partial);
        assert_eq!(past_limit.links.len(), INDEX_LINKS);
        assert!(!past_limit.mentions.contains(&(INDEX_LINKS + 1)));
        assert!(past_limit.mentions.contains(&(INDEX_LINKS + 2)));
    }

    #[test]
    fn toggling_a_line_preserves_every_other_byte() {
        let text = "记录\r\n　- [ ] 确认\r\n- [ ] 确认";
        let next = toggle(text, 1).unwrap();
        assert_eq!(next, "记录\r\n　- [x] 确认\r\n- [ ] 确认");
        assert_eq!(toggle(&next, 1).unwrap(), text);
        assert!(toggle(text, 0).is_none());
        assert!(toggle(text, 3).is_none());
    }
}
