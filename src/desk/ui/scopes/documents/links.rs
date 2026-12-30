use super::*;
#[cfg(test)]
use prose::INDEX_LINKS;
const OUTLINE_LIMIT: usize = 128;

fn toggle(text: &str, index: usize) -> Option<String> {
    let mut offset = 0;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        if n == index {
            let (prefix, tail) = line.split_once('[')?;
            let marker = prefix.trim_start_matches(['>', ' ', '\t', '　']).trim_end();
            if !(matches!(marker, "+" | "-" | "*")
                || marker
                    .strip_suffix(['.', ')'])
                    .is_some_and(|d| !d.is_empty() && d.bytes().all(|x| x.is_ascii_digit())))
            {
                return None;
            }
            let target = match tail.get(..2)? {
                " ]" => "x",
                "X]" | "x]" => " ",
                _ => return None,
            };
            let at = offset + prefix.len() + 1;
            let mut next = text.to_string();
            next.replace_range(at..at + 1, target);
            return Some(next);
        }
        offset += line.len();
    }
    None
}

pub(super) type Titles<'a> = BTreeMap<&'a str, Vec<Id>>;
pub(super) fn section(name: &str) -> Div {
    column().flex_none().mt(px(16.)).mb(px(5.)).child(
        caption(name)
            .font_weight(FontWeight::MEDIUM)
            .line_height(px(20.)),
    )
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
    pub(super) fn link_target(
        &self,
        id: Id,
        label: String,
        key: String,
        backlink: Option<Id>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let glyph = if backlink.is_none() {
            Icon::Link
        } else {
            Icon::File
        };
        control(key)
            .w_full()
            .px(px(3.))
            .gap(px(8.))
            .h(px(29.))
            .text_size(px(13.))
            .justify_start()
            .text_color(rgb(colors().subtle))
            .child(crate::icons::icon_at(glyph, colors().muted, 14.))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .on_click(cx.listener(move |a, _, w, cx| {
                if a.room.is_resource_map() {
                    a.select_map_node(id, w, cx);
                } else if let Some(target) = backlink {
                    if let Some((here, rev, _)) = &a.room.opened
                        && *here == target
                    {
                        a.follow_destination(target, *rev, Destination::Backlink(id), w, cx);
                    }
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
            .child(section(&if valid == links.len() {
                format!("提到的资料  {valid}")
            } else {
                format!("提到的资料  {}  ·  可打开 {valid}", links.len())
            }));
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
                    result = result.child(self.link_target(
                        id,
                        title,
                        format!("outgoing-{i}-{id}"),
                        None,
                        cx,
                    ));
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
            && !references.checking_titles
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
            let mut header = row().flex_none().child(
                caption("大纲")
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(20.))
                    .flex_1(),
            );
            if lib.map.is_some() {
                header = header.child(
                    control("read-selected")
                        .child("打开原文")
                        .on_click(cx.listener(move |a, _, w, cx| a.open_resource(id, w, cx))),
                );
            }
            info = info.child(header.mb(px(5.)));
            if lib.current_index.headings.is_empty() {
                info = info.child(caption("当前资料没有可用标题。"));
            }
            if lib.current_index.headings.len() > OUTLINE_LIMIT {
                info = info.child(caption(format!(
                    "仅列前 {OUTLINE_LIMIT} 个标题，正文可连续滚动。"
                )));
            }
            let headings = lib
                .current_index
                .headings
                .iter()
                .filter(|(n, _)| {
                    !(**n == 0
                        && lib.leading_title().is_some()
                        && lib.current_index.headings.len() > 1)
                })
                .take(OUTLINE_LIMIT);
            let count = headings.clone().count();
            for (&index, (level, heading)) in headings.take(self.link_limit(0, id, count)) {
                let revision = doc.revision;
                info = info.child(
                    action_row(("outline", index), heading)
                        .h(px(28.))
                        .text_size(px(13.))
                        .text_color(rgb(colors().text))
                        .pl(px((level.saturating_sub(2).min(3) * 12 + 4) as f32))
                        .on_click(cx.listener(move |a, _, w, cx| {
                            if a.room.document == Some(id)
                                && a.room.library.place.is_some_and(|p| p.revision == revision)
                            {
                                if a.room.is_resource_map() {
                                    a.open_resource_at_line(id, revision, index, w, cx);
                                    return;
                                }
                                let lib = &mut a.room.library;
                                lib.inspector.overlay = false;
                                a.locate_passage(index, cx);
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
        if !work.is_empty() {
            info = info.child(section(&format!("关联工作  {}", work.len())));
        }
        for item in work.iter().take(self.link_limit(3, id, work.len())) {
            let work_id = item.id;
            info = info.child(
                pane::entry_inline(
                    format!("linked-work-{work_id}"),
                    Icon::List,
                    item.title.clone(),
                    None,
                    false,
                )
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
        info = info.children(self.more_links(3, id, work.len(), cx));
        if let Some(links) = connections {
            info = info.child(links);
        }
        let members = env.members.iter().filter(|m| m.item == id).count();
        info = info
            .child(section("文档属性"))
            .child(pane::fact("归属", scope_caption(&self.shown, doc.home)))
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
            .child(pane::fact(
                "格式",
                directory::revision_label(&doc.media).to_owned(),
            ))
            .child(pane::fact("目录", self.document_group(id).to_owned()));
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

fn unique(titles: &Titles, name: &str) -> Option<Id> {
    match titles.get(name)?.as_slice() {
        [id] => Some(*id),
        _ => None,
    }
}

enum Destination<'a> {
    Link(&'a str),
    Backlink(Id),
}

impl Workbench {
    // Validate both endpoints after the SDK read, before changing history.
    pub(in crate::desk::ui::scopes) fn follow_note(
        &mut self,
        from: Id,
        revision: Id,
        target: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.follow_destination(from, revision, Destination::Link(target), w, cx)
    }

    fn follow_destination(
        &mut self,
        from: Id,
        revision: Id,
        route: Destination<'_>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.room.editing()
            || self.read_denied
            || self.sending
            || self.source_text(from, revision).is_none()
        {
            return;
        }
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        let scope = self.shown.scope;
        let (id, name, anchor, mention) = match route {
            Destination::Link(target) => {
                let (name, anchor) = target.split_once('#').unwrap_or((target, ""));
                let name = name.trim();
                let id = if name.is_empty() {
                    from
                } else if let Some(id) = self
                    .room
                    .library
                    .link_titles(env, scope)
                    .and_then(|titles| unique(&titles, name))
                {
                    id
                } else {
                    self.error = Some("未找到唯一可见的同名资料。请在目录核对标题。".into());
                    cx.notify();
                    return;
                };
                (id, name, anchor, None)
            }
            Destination::Backlink(id) => {
                let Some(name) = self.room.library.title(env, from) else {
                    return;
                };
                if !self
                    .room
                    .library
                    .references(env, scope)
                    .edges
                    .contains(&(id, from))
                {
                    return;
                }
                (id, name, "", Some(name.to_owned()))
            }
        };
        let Some(doc) = env.resources.iter().find(|r| r.id == id) else {
            return;
        };
        let rev = doc.revision;
        let md = doc.media == "text/markdown";
        let name = name.trim().to_owned();
        let anchor = anchor.trim().to_owned();
        let ticket = self.room.load;
        self.room.library.link_ticket = self.room.library.link_ticket.wrapping_add(1);
        self.room.library.spotlight = None;
        let serial = self.room.library.link_ticket;
        if self.room.document == Some(id) && mention.is_none() {
            let line = if anchor.is_empty() {
                Some(0)
            } else {
                self.room.library.current_index.resolve(&anchor)
            };
            if let Some(line) = line {
                self.remember();
                self.locate_passage(line, cx);
                self.error = None;
            } else {
                self.error = Some("标题或段落不存在或有重名，仍在原处。".into());
            }
            cx.notify();
            return;
        }
        let desk = self.shown.clone();

        let expected = if mention.is_some() { from } else { id };
        cx.spawn_in(w, async move |this, cx| {
            let loaded = cx
                .background_spawn(async move {
                    let text = desk.read_resource(id, rev).ok()?;
                    let index = outline_of(&text, md);
                    let line = if let Some(name) = mention {
                        index.mention_line(&name)
                    } else if anchor.is_empty() {
                        Some(0)
                    } else {
                        index.resolve(&anchor)
                    };
                    Some((text, index, line))
                })
                .await;
            let _ = this.update_in(cx, |a, w, cx| {
                if a.page != Page::Scopes
                    || a.shown.scope != scope
                    || a.room.load != ticket
                    || a.room.library.link_ticket != serial
                    || a.read_denied
                    || a.room.editing()
                    || a.sending
                    || a.source_text(from, revision).is_none()
                {
                    return;
                }
                let Some(env) = a.room.visible_env(&a.shown) else {
                    return;
                };
                if !env
                    .resources
                    .iter()
                    .any(|r| r.id == id && r.revision == rev)
                    || (!name.is_empty()
                        && a.room
                            .library
                            .link_titles(env, scope)
                            .and_then(|titles| unique(&titles, &name))
                            != Some(expected))
                {
                    return;
                }
                match loaded {
                    Some((text, index, Some(line))) => {
                        a.open_resource(id, w, cx);
                        if a.room.document == Some(id) {
                            a.room.library.install(id, rev, index);
                            a.room.opened = Some((id, rev, text));
                            a.locate_passage(line, cx);
                        }
                    }
                    Some((_, _, None)) => {
                        a.error = Some("标题或段落不存在或有重名，仍在原处。".into())
                    }
                    None => a.error = Some("无法核对资料及版本，仍在原处。".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(in crate::desk::ui::scopes) fn toggle_note_check(
        &mut self,
        (op, id, rev): (Operation, Id, Id),
        index: usize,
        checked: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending
            || !self.can_write()
            || self.offline.is_some()
            || self.read_denied
            || self.room.composing(cx)
        {
            return;
        }
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        if !env.editable
            || !env
                .resources
                .iter()
                .any(|r| r.id == id && r.revision == rev && r.home == self.shown.scope)
        {
            return;
        }
        let Some(text) = self.source_text(id, rev) else {
            return;
        };
        let is_doc = self.room.document == Some(id);
        let model = if is_doc {
            &self.room.library.current_index
        } else if let Some(index) = self.room.journal.markdown(id) {
            index
        } else {
            return;
        };
        if !model.checks.contains_key(&index) {
            return;
        }
        let source = match &self.room.editor {
            Some(Editor {
                document: DocumentEdit::Checklist(pending),
                op: Operation::Revise(current),
                ..
            }) if *current == id => pending,
            Some(_) => return,
            None => text,
        };
        let Some(next) = toggle(source, index) else {
            return;
        };
        if next.lines().nth(index).is_none_or(|line| {
            line.split_once('[')
                .is_none_or(|(_, tail)| tail.starts_with(" ]") == checked)
        }) {
            return;
        }
        if self.room.editor.is_none() {
            self.edit_object(op, w, cx);
        }
        if let Some(editor) = &mut self.room.editor {
            if is_doc {
                if editor.initial == next {
                    self.room.editor = None;
                } else {
                    editor.document = DocumentEdit::Checklist(next);
                    editor.discard = false;
                }
                w.focus(&self.focus, cx);
            } else {
                editor.field.update(cx, |s, cx| s.replace_all(next, w, cx));
            }
            self.error = None;
            cx.notify();
        }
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
        let o = outline_of(
            "看[[海报]]与[[同名]]，再看[[海报]]。\n\n~~~\n[[未知]]\n~~~",
            true,
        );
        assert_eq!(o.links, ["海报", "同名"]);
        assert_eq!(unique(&titles, "海报"), Some(id));
        assert_eq!(unique(&titles, "同名"), None);
        assert_eq!(unique(&titles, "未知"), None);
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
