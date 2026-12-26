//! A reading aid, not a durable relation. Index only exact revisions actually
//! opened in this scope. No traversal, external link previews or background reads.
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
    partial: bool,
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
pub(super) fn titles(env: &Environment, scope: Id) -> Titles<'_> {
    let mut result = Titles::new();
    for id in visible_documents(env, scope) {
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
    let mut fence = None;
    let mut known = BTreeSet::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        if let Some(delimiter) = fence {
            if trimmed.starts_with(delimiter) {
                fence = None
            }
            continue;
        }
        if let Some(marker) = ["\u{60}\u{60}\u{60}", "~~~"]
            .into_iter()
            .find(|s| trimmed.starts_with(s))
        {
            fence = Some(marker);
            continue;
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
            if title.len() > MAX_TITLE_BYTES || known.len() >= INDEX_LINKS {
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
fn section(name: &str) -> Div {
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
            value = &line.trim_start()[6..];
            let check = div()
                .size(px(13.))
                .rounded(px(2.))
                .border_1()
                .border_color(rgb(colors().muted))
                .flex()
                .items_center()
                .justify_center();
            let check = if *checked {
                check
                    .bg(rgb(colors().text))
                    .border_color(rgb(colors().text))
                    .child(crate::icons::icon_at(Icon::Check, colors().panel, 11.))
            } else {
                check
            };
            let mut tick = control(("document-checkbox", index))
                .px_0()
                .w(px(16.))
                .h(px(28.))
                .child(check)
                .aria_label("修改正文勾选，不改变工作状态");
            if editable && let Some((id, revision, _)) = &self.room.opened {
                let (id, revision) = (*id, *revision);
                tick = tick.on_click(cx.listener(move |a, _, w, cx| {
                    if a.room.document != Some(id) || a.room.editing() {
                        return;
                    }
                    let Some(next) = a
                        .source_text(id, revision)
                        .and_then(|text| toggle(text, index))
                    else {
                        return;
                    };
                    a.edit_object(Operation::Revise(id), w, cx);
                    if let Some(editor) = &a.room.editor {
                        editor.field.update(cx, |s, cx| s.set_value(next, w, cx));
                        a.notice = Some("只修改正文勾选，保存后生效。关联工作状态不变。".into());
                        cx.notify();
                    }
                }));
            }
            part = part
                .flex()
                .items_center()
                .min_h(px(34.))
                .gap(px(10.))
                .child(tick);
            if *checked {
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
                .my(px(17.))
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
                            || !visible_documents(env, app.shown.scope).contains(&id)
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
    fn link_target(
        &self,
        id: Id,
        label: String,
        key: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        action_row(key, label)
            .text_color(rgb(colors().accent))
            .child(icon(Icon::Right, colors().muted))
            .on_click(cx.listener(move |a, _, w, cx| {
                a.open_resource(id, w, cx);
                if a.room.library.narrow {
                    a.room.library.details = Some(false);
                }
            }))
    }
    fn outgoing(&self, env: &Environment, cx: &mut Context<Self>) -> Div {
        let lib = &self.room.library;
        let links = &lib.current_index.links;
        let docs = titles(env, self.shown.scope);
        let mut result = column()
            .flex_none()
            .child(section(&format!("文中链接  {}", links.len())));
        if lib.current_index.partial {
            result = result
                .child(caption("链接索引已达上限，请核对正文。").text_color(rgb(colors().amber)));
        }
        if links.is_empty() {
            return result.child(caption("暂无文中链接。"));
        }
        for (i, name) in links.iter().enumerate() {
            let ids = docs.get(name.as_str()).map_or(&[][..], Vec::as_slice);
            if ids.is_empty() {
                result = result
                    .child(caption(format!("未解析 · {name}")).text_color(rgb(colors().amber)));
                if env.editable && self.offline.is_none() {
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
        result
    }
    fn backlinks(&self, env: &Environment, id: Id, cx: &mut Context<Self>) -> Div {
        let Some(name) = env.labels.get(&id) else {
            return column()
                .child(section("提及本文"))
                .child(caption("未载入本文标题，暂无法匹配。"));
        };
        let visible = visible_documents(env, self.shown.scope);
        let mut seen = 0;
        let mut mentions = Vec::new();
        let mut names = 0;
        for &other in &visible {
            if env.labels.get(&other) == Some(name) {
                names += 1;
            }
            if let Some((_, links)) = self.room.library.mentions.get(&other) {
                seen += 1;
                if other != id && links.contains(name) {
                    mentions.push(other);
                }
            }
        }
        let mut result = column()
            .flex_none()
            .child(section(&format!("提及本文  {}", mentions.len())));
        for other in mentions {
            result = result.child(self.link_target(
                other,
                label(env, other),
                format!("mention-{other}"),
                cx,
            ));
        }
        if names > 1 {
            result = result.child(
                caption("有同名资料，只能确认提及了此标题。").text_color(rgb(colors().amber)),
            );
        }
        result.child(
            caption(format!("仅含本窗口已读资料 · {seen}/{}", visible.len()))
                .id("backlink-coverage")
                .text_size(px(11.))
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(
                        "按当前修订匹配，每篇最多索引 96 个标题，每个不超过 512 字节。",
                    )
                    .build(w, cx)
                }),
        )
    }
    pub(super) fn resource_map(
        &self,
        env: &Environment,
        id: Id,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let horizontal = width >= 630.;
        let mut flow = if horizontal {
            row().items_start()
        } else {
            column()
        };
        flow = flow.flex_none().w_full().gap_3();
        let node = column()
            .flex_1()
            .p_3()
            .rounded_lg()
            .bg(rgb(colors().event_fill))
            .child(caption("当前原文"))
            .child(
                div()
                    .mt_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label(env, id)),
            )
            .child(
                control("read-current")
                    .mt_2()
                    .child("打开原文")
                    .on_click(cx.listener(|a, _, _, cx| {
                        a.room.library.map = false;
                        cx.notify()
                    })),
            );
        let arrow = || {
            div()
                .pt_3()
                .text_color(rgb(colors().accent))
                .child(if horizontal { "→" } else { "↓" })
        };
        let mut incoming = self.backlinks(env, id, cx);
        let mut outgoing = self.outgoing(env, cx);
        if horizontal {
            incoming = incoming.flex_1();
            outgoing = outgoing.flex_1();
        }
        flow = flow
            .child(incoming)
            .child(arrow())
            .child(node)
            .child(arrow())
            .child(outgoing);
        column()
            .flex_1()
            .p_4()
            .child(title("资料链接"))
            .child(caption("仅显示文档间的提及，不影响工作依赖和就绪判断。").my_2())
            .child(
                column()
                    .id("document-map-scroll")
                    .overflow_y_scroll()
                    .flex_1()
                    .child(flow),
            )
    }
    pub(super) fn document_info(&self, env: &Environment, id: Id, cx: &mut Context<Self>) -> Div {
        let Some(doc) = env.resources.iter().find(|r| r.id == id) else {
            return column();
        };
        let mut info = column().flex_none();
        let lib = &self.room.library;
        if !lib.map {
            info = info.child(title("大纲").text_size(px(13.)).mb_2());
            if lib.current_index.headings.is_empty() {
                info = info.child(caption("当前资料没有可用标题。"));
            }
            if lib.current_index.headings.len() > OUTLINE_LIMIT {
                info = info.child(caption(format!(
                    "仅列前 {OUTLINE_LIMIT} 个标题，全文可翻页查看。"
                )));
            }
            for (&index, (level, heading)) in lib.current_index.headings.iter().take(OUTLINE_LIMIT)
            {
                if index == 0 && *level == 1 && lib.current_index.headings.len() > 1 {
                    continue;
                }
                let revision = doc.revision;
                info = info.child(
                    action_row(("outline", index), format!("#   {heading}"))
                        .pl(px((level.saturating_sub(2).min(3) * 12 + 4) as f32))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            if a.room.document == Some(id)
                                && a.room.library.place.is_some_and(|p| p.revision == revision)
                            {
                                let lib = &mut a.room.library;
                                if lib.narrow {
                                    lib.details = Some(false);
                                }
                                lib.go_to_line(index);
                                cx.notify();
                            }
                        })),
                );
            }
        }
        if !lib.map {
            info = info
                .child(self.outgoing(env, cx))
                .child(self.backlinks(env, id, cx));
        }
        info = info.child(section("关联工作"));
        let mut work = false;
        for link in env
            .relations
            .iter()
            .filter(|r| r.kind == RelationKind::Describes && r.target == id)
        {
            let Some(item) = env.items.iter().find(|i| i.id == link.source) else {
                continue;
            };
            let work_id = item.id;
            work = true;
            info = info.child(
                action_row(format!("linked-work-{work_id}"), item.title.clone())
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
        if !work {
            info = info.child(caption("没有已载入的关联工作。"));
        }
        info = info.child(section("文档属性")).child(caption(format!(
            "归属 · {}",
            scope_caption(&self.shown, doc.home)
        )));
        for member in env.members.iter().filter(|m| m.item == id) {
            info = info.child(caption(format!(
                "收录 · {}",
                scope_caption(&self.shown, member.scope)
            )));
        }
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
        if env.editable && self.offline.is_none() {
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
    fn toggling_a_line_preserves_every_other_byte() {
        let text = "记录\r\n　- [ ] 确认\r\n- [ ] 确认";
        let next = toggle(text, 1).unwrap();
        assert_eq!(next, "记录\r\n　- [x] 确认\r\n- [ ] 确认");
        assert_eq!(toggle(&next, 1).unwrap(), text);
        assert!(toggle(text, 0).is_none());
        assert!(toggle(text, 3).is_none());
    }
}
