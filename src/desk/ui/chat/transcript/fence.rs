//! Keep GPUI's selectable code, also when a neighbouring block is folded.
//! Offsets are UTF-8 bytes in the exact rendered Markdown snapshot.
use super::*;
use gpui_kit::base::text::{MarkdownNode, TextView, markdown_ast::Node};
use std::collections::{BTreeSet, HashMap};

#[derive(Default)]
pub(super) struct Folds {
    by_message: HashMap<usize, (Arc<Anchor>, BTreeSet<usize>)>,
    revision: u64,
}
impl Folds {
    fn toggle(&mut self, key: Arc<Anchor>, offset: usize) {
        self.revision = self.revision.wrapping_add(1);
        let index = key.index;
        let entry = self
            .by_message
            .entry(index)
            .or_insert_with(|| (key.clone(), BTreeSet::new()));
        if entry.0 != key {
            *entry = (key, BTreeSet::new());
        }
        if !entry.1.remove(&offset) {
            entry.1.insert(offset);
        }
        if entry.1.is_empty() {
            self.by_message.remove(&index);
        }
    }

    pub(super) fn bind(
        &self,
        view: TextView,
        key: Arc<Anchor>,
        small: bool,
        cx: &mut Context<Workbench>,
    ) -> TextView {
        let host = cx.weak_entity();
        let toggle = move |key: Arc<Anchor>, offset, cx: &mut App| {
            let _ = host.update(cx, |app, cx| {
                if key.matches(app) {
                    let state = &mut app.chat_panels.transcript;
                    state.selection = None;
                    state.fences.toggle(key, offset);
                    cx.notify();
                }
            });
        };
        let fold = toggle.clone();
        let host = cx.weak_entity();
        let open_key = key.clone();
        let mut style = rich_text::style(colors());
        let mut block = style
            .code_block()
            .clone()
            .pt(px(if small { 46. } else { 39. }));
        block.overflow.x = Some(gpui_kit::Overflow::Scroll);
        style = style.with_code_block(block);
        let view = view.style(style).code_block_actions(move |code, _, _| {
            let lang = code.lang().unwrap_or_else(|| "代码".into());
            let body = code.code();
            let mut tools = row()
                .gap_1()
                .child(caption(lang.to_string()).truncate().max_w(px(98.)));
            let key = key.clone();
            if let Some(pos) = code.span.as_ref().map(|s| s.start) {
                let toggle = fold.clone();
                let key = key.clone();
                tools = tools.child(
                    control("fold-code")
                        .h(px(if small { 38. } else { 26. }))
                        .px_1()
                        .child(icon(Icon::Down, colors().muted))
                        .tooltip(|w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("折叠代码").build(w, cx)
                        })
                        .on_click(move |_, _, cx| toggle(key.clone(), pos, cx)),
                );
            }
            let host = host.clone();
            tools.child(
                control("copy-code")
                    .h(px(if small { 38. } else { 26. }))
                    .px_1()
                    .child(icon(Icon::Duplicate, colors().muted))
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("复制代码").build(w, cx)
                    })
                    .on_click(move |_, _, cx| {
                        if host
                            .read_with(cx, |app, _| key.matches(app))
                            .unwrap_or(false)
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(body.to_string()));
                            let _ = host.update(cx, |app, cx| {
                                app.flash(FeedbackLine::Done("已复制代码"), cx)
                            });
                        }
                    }),
            )
        });
        let Some((saved, hidden)) = self
            .by_message
            .get(&open_key.index)
            .filter(|(k, _)| k == &open_key)
        else {
            return view;
        };
        let hidden = hidden.clone();
        let key = saved.clone();
        let ext = rich_text::markdown()
            .parser_revision(self.revision)
            .block_parser(move |node, ctx| {
                let Node::Code(code) = node else { return None };
                let offset = ctx.offset() + code.position.as_ref()?.start.offset;
                if !hidden.contains(&offset) {
                    return None;
                }
                let title = format!(
                    "{} · {} 行",
                    code.lang.as_deref().unwrap_or("代码"),
                    code.value.lines().count()
                );
                Some(
                    MarkdownNode::new("folded-code", (offset, title))
                        .text(code.value.clone())
                        .markdown(ctx.node_source(node)?.to_owned()),
                )
            })
            .block_renderer("folded-code", move |node, _, _| {
                let (pos, title) = node
                    .data::<(usize, String)>()
                    .expect("registered only for folded code");
                let pos = *pos;
                let key = key.clone();
                let toggle = toggle.clone();
                control(("expand-code", pos))
                    .w_full()
                    .justify_start()
                    .h(px(if small { 44. } else { 35. }))
                    .bg(rgb(colors().soft))
                    .child(icon(Icon::Right, colors().subtle))
                    .child(caption(title.clone()))
                    .on_click(move |_, _, cx| toggle(key.clone(), pos, cx))
            });
        view.markdown_extensions(ext)
    }
}
