//! Keep GPUI's selectable code, also when a neighbouring block is folded.
//! Offsets are UTF-8 bytes in the exact rendered Markdown snapshot.
use super::figure::Figure;
use super::*;
use gpui_kit::base::text::{MarkdownNode, TextView, markdown_ast::Node};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Default)]
struct States {
    folded: BTreeSet<usize>,
    source: BTreeSet<usize>,
}
#[derive(Default)]
pub(super) struct Folds {
    by_message: HashMap<usize, (Arc<Anchor>, States)>,
    revision: u64,
}
impl Folds {
    fn toggle(&mut self, key: Arc<Anchor>, offset: usize, prefer_code: bool) {
        self.revision = self.revision.wrapping_add(1);
        let index = key.index;
        let entry = self
            .by_message
            .entry(index)
            .or_insert_with(|| (key.clone(), States::default()));
        if entry.0 != key {
            *entry = (key, States::default());
        }
        let set = if prefer_code {
            &mut entry.1.source
        } else {
            &mut entry.1.folded
        };
        if !set.remove(&offset) {
            set.insert(offset);
        }
        if entry.1.folded.is_empty() && entry.1.source.is_empty() {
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
        let toggle = move |key: Arc<Anchor>, offset, source, cx: &mut App| {
            let _ = host.update(cx, |app, cx| {
                if key.matches(app) {
                    let state = &mut app.chat_panels.transcript;
                    state.selection = None;
                    state.fences.toggle(key, offset, source);
                    cx.notify();
                }
            });
        };
        let fold = toggle.clone();
        let host = cx.weak_entity();
        let open_key = key.clone();
        let modes = self
            .by_message
            .get(&key.index)
            .filter(|(k, _)| k == &key)
            .map(|(_, m)| m.clone())
            .unwrap_or_default();
        let sources = modes.source.clone();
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
                if sources.contains(&pos) {
                    let restore = fold.clone();
                    let k = key.clone();
                    tools = tools.child(
                        control("show-figure")
                            .px_1()
                            .h(px(if small { 38. } else { 26. }))
                            .child(caption("看图"))
                            .on_click(move |_, _, cx| restore(k.clone(), pos, true, cx)),
                    );
                }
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
                        .on_click(move |_, _, cx| toggle(key.clone(), pos, false, cx)),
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
        let key = open_key;
        let chart_key = key.clone();
        let chart_host = cx.weak_entity();
        let show_code = toggle.clone();
        let ext = rich_text::markdown()
            .parser_revision(self.revision)
            .block_parser(move |node, ctx| {
                let Node::Code(code) = node else { return None };
                let offset = ctx.offset() + code.position.as_ref()?.start.offset;
                if !modes.folded.contains(&offset) {
                    if modes.source.contains(&offset) {
                        return None;
                    }
                    let raw = ctx.node_source(node)?;
                    let figure = Figure::parse(offset, code.lang.as_deref()?, raw, &code.value)?;
                    return Some(
                        MarkdownNode::new("local-figure", figure)
                            .text(code.value.clone())
                            .markdown(raw.to_owned()),
                    );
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
            .block_renderer("local-figure", move |node, window, cx| {
                let fig = node
                    .data::<Figure>()
                    .expect("registered only for bounded native figures");
                let pos = fig.pos;
                let k = chart_key.clone();
                let toggle = show_code.clone();
                let host = chart_host.clone();
                let identity = chart_key.clone();
                let body = fig.body.clone();
                let height = px(if small { 40. } else { 27. });
                column()
                    .w_full()
                    .min_w_0()
                    .bg(rgb(colors().card))
                    .rounded_md()
                    .child(
                        row()
                            .px_2()
                            .pt_1()
                            .w_full()
                            .gap_1()
                            .child(div().flex_1().child(caption(fig.label())))
                            .child(
                                control(("figure-source", pos))
                                    .px_1()
                                    .h(height)
                                    .child(caption("源码"))
                                    .on_click(move |_, _, cx| toggle(k.clone(), pos, true, cx)),
                            )
                            .child(
                                control(("figure-copy", pos))
                                    .px_1()
                                    .h(height)
                                    .child(icon(Icon::Duplicate, colors().muted))
                                    .tooltip(|w, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new("复制图表源码")
                                            .build(w, cx)
                                    })
                                    .on_click(move |_, _, cx| {
                                        if host
                                            .read_with(cx, |app, _| identity.matches(app))
                                            .unwrap_or(false)
                                        {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                body.to_string(),
                                            ));
                                            let _ = host.update(cx, |app, cx| {
                                                app.flash(FeedbackLine::Done("已复制图表源码"), cx)
                                            });
                                        }
                                    }),
                            ),
                    )
                    .child(fig.draw(window, cx))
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
                    .on_click(move |_, _, cx| toggle(key.clone(), pos, false, cx))
            });
        view.markdown_extensions(ext)
    }
}
