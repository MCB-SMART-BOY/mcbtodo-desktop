use super::*;
use gpui_kit::prelude::FluentBuilder as _;

impl Workbench {
    pub(in crate::desk::ui) fn lookup_view(
        &self,
        p: &Lookup,
        body: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let generation = p.generation;
        let compact = width < 660. || height < 460.;
        let (search_x, search_width) = search_bounds(width);
        let popup_w = if compact {
            width - 16.
        } else {
            search_width.max(420.)
        };
        let field_width = if compact { popup_w } else { search_width };
        // Keep the same active input through preedit, pagination and selection.
        // The top bar omits its passive search affordance during a lookup.
        let field = row()
            .occlude()
            .flex_none()
            .w(px(field_width))
            .h(px(29.))
            .px_2()
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(if p.part == LookupPart::Results {
                colors().focus
            } else {
                colors().border
            }))
            .bg(rgb(colors().field))
            .child(icon(Icon::Find, colors().accent))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&p.input)
                        .appearance(false)
                        .aria_label("查找当前范围")
                        .w_full(),
                ),
            )
            .child(
                control("close-lookup")
                    .h(px(24.))
                    .text_size(px(11.))
                    .child("Esc")
                    .on_click(cx.listener(|app, _, w, cx| app.close_lookup(w, cx))),
            );
        let coverage = p.coverage.clone();
        let mut card = column()
            .w_full()
            .rounded(px(11.))
            .when(!compact, |s| {
                s.shadow(crate::components::flyout_shadow())
                    .bg(crate::components::frosted_surface())
            })
            .when(compact, |s| s.flex_1().min_h_0().bg(rgb(colors().panel)))
            .p_2()
            .border_1()
            .border_color(rgb(colors().border))
            .child(
                row()
                    .px_2()
                    .h(px(28.))
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.shown.scope_label()),
                    )
                    .when(!p.show_coverage, |s| {
                        s.child(
                            caption(coverage.clone())
                                .max_w(px(popup_w * 0.70))
                                .truncate()
                                .text_size(px(11.)),
                        )
                    }),
            );
        if p.show_coverage {
            card = card.child(
                caption(coverage)
                    .whitespace_normal()
                    .line_height(px(17.))
                    .text_size(px(11.))
                    .px_2()
                    .pb_2(),
            );
        }
        let reserved = if p.show_coverage { 226. } else { 158. };
        let mut results = column()
            .id("lookup-results")
            .overflow_y_scroll()
            .when(compact, |s| s.flex_1().min_h_0())
            .when(!compact, |s| {
                s.max_h(px((height - reserved).clamp(84., 470.)))
            })
            .track_scroll(&p.scroll);
        if p.hits.is_empty() {
            results = results.child(
                caption(if p.pending {
                    "正在查找…"
                } else {
                    "本次已查的内容没有匹配"
                })
                .px_2()
                .py_5(),
            );
        }
        // One child per destination keeps the keyboard index and scroll target
        // identical. Section labels are attached to their first destination.
        let mut prev = None;
        for (i, hit) in p.hits.iter().enumerate() {
            let target = hit.target;
            let (group, kind) = target.group();
            let selected = p.selected == i && p.part == LookupPart::Results;
            let id = target.id();
            let hint = format!("{}\n{}\n#{id}", hit.title, hit.note);
            let mut block = column().flex_none();
            if prev != Some(group) {
                block = block.child(
                    caption(target.label())
                        .text_size(px(12.))
                        .px_2()
                        .h(px(24.))
                        .pt_1(),
                );
                prev = Some(group);
            }
            let ink = if selected {
                colors().accent
            } else {
                colors().text
            };
            let mut line = row()
                .id(("search-result", i))
                .w_full()
                .h(px(54.))
                .px_3()
                .rounded(px(6.))
                .cursor_pointer()
                .when(selected, |s| s.bg(rgb(colors().selected_tint)))
                .child(icon(kind, ink))
                .child(
                    column()
                        .flex_1()
                        .gap_0()
                        .child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(21.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(ink))
                                .truncate()
                                .child(hit.title.clone()),
                        )
                        .child(
                            row()
                                .gap_1()
                                .child(caption(hit.note.clone()).text_size(px(11.)).truncate())
                                .child(
                                    caption(format!("·  #{:.8}", id.to_string()))
                                        .text_size(px(11.))
                                        .flex_none(),
                                ),
                        ),
                )
                .tooltip(move |w, cx| calendar::hover_note(&hint).build(w, cx))
                .on_click(cx.listener(move |app, _, w, cx| {
                    app.visit_hit(Some((generation, target)), w, cx)
                }));
            if selected {
                line = line.child(div().text_color(rgb(ink)).child("↵"));
            } else {
                line = line.hover(|s| s.bg(rgb(colors().hover)));
            }
            results = results.child(block.child(line));
        }
        let mut footer = row()
            .flex_none()
            .mt_2()
            .pt_2()
            .px_2()
            .border_t_1()
            .border_color(rgb(colors().border))
            .child(
                column()
                    .flex_1()
                    .child(
                        caption("↑ ↓ 选择    Tab 切换    ↵ 确认")
                            .text_size(px(11.))
                            .truncate(),
                    )
                    .child(
                        caption(p.warning.unwrap_or("仅当前范围，未查私人会话和未保存草稿"))
                            .text_size(px(11.))
                            .text_color(rgb(if p.warning.is_some() {
                                colors().amber
                            } else {
                                colors().muted
                            }))
                            .whitespace_normal(),
                    ),
            )
            .child(
                control("lookup-coverage")
                    .when(p.part == LookupPart::Coverage, |s| {
                        s.border_1()
                            .border_color(rgb(colors().focus))
                            .bg(rgb(colors().selected_tint))
                    })
                    .text_size(px(12.))
                    .px_1()
                    .text_color(rgb(colors().accent))
                    .child(if p.show_coverage {
                        "收起覆盖"
                    } else {
                        "查看覆盖"
                    })
                    .on_click(cx.listener(|app, _, _, cx| {
                        if let Some(p) = &mut app.lookup {
                            p.show_coverage = !p.show_coverage;
                            cx.notify();
                        }
                    })),
            );
        if p.more.any() {
            footer = footer.child(
                control("more-hits")
                    .when(p.part == LookupPart::More, |s| {
                        s.border_1()
                            .border_color(rgb(colors().focus))
                            .bg(rgb(colors().selected_tint))
                    })
                    .px_1()
                    .child("更多结果")
                    .on_click(cx.listener(|app, _, _, cx| app.query_lookup(Request::Expand, cx))),
            );
        }
        card = card.child(results).child(footer);
        window_content()
            .relative()
            // The active InputState owns Enter (including IME confirmation).
            // Sharing DailyPalette would dispatch its AcceptMenu a second time.
            .key_context("DailyLookup")
            .track_focus(&self.focus)
            .capture_action(cx.listener(|app, _: &Dismiss, w, cx| {
                if app
                    .lookup
                    .as_ref()
                    .is_some_and(|p| p.input.read(cx).is_composing())
                {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                app.close_lookup(w, cx);
            }))
            .capture_action(cx.listener(|app, _: &DrawerNext, _, cx| {
                cx.stop_propagation();
                app.cycle_lookup(false, cx)
            }))
            .capture_action(cx.listener(|app, _: &DrawerPrev, _, cx| {
                cx.stop_propagation();
                app.cycle_lookup(true, cx)
            }))
            .capture_action(cx.listener(|app, _: &PickPrev, _, cx| {
                cx.stop_propagation();
                app.step_hit(-1, cx)
            }))
            .capture_action(cx.listener(|app, _: &PickNext, _, cx| {
                cx.stop_propagation();
                app.step_hit(1, cx)
            }))
            .when(!compact, |s| s.child(self.header(width, cx)).child(body))
            .when(compact, |s| s.bg(rgb(colors().panel)))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .flex()
                    .justify_center()
                    .pt(px(7.))
                    .when(compact, |s| s.pb(px(8.)))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .id("lookup-dismiss")
                            .on_click(cx.listener(|app, _, w, cx| app.close_lookup(w, cx))),
                    )
                    .child(
                        column()
                            .w(px(popup_w))
                            .items_center()
                            .when(!compact, |c| {
                                c.ml(px((search_x + search_width * 0.5 - width * 0.5) * 2.))
                            })
                            .gap(px(7.))
                            .child(field)
                            .child(card.w_full().occlude()),
                    ),
            )
    }
}
