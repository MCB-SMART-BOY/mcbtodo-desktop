use super::*;
use crate::components::pane;
use gpui_kit::prelude::FluentBuilder as _;

impl Workbench {
    fn lookup_composing(&self, cx: &App) -> bool {
        self.lookup
            .as_ref()
            .is_some_and(|p| p.input.read(cx).is_composing())
    }

    pub(in crate::desk::ui) fn lookup_view(
        &self,
        p: &Lookup,
        body: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let generation = p.generation;
        // InputState keeps focus through preedit, pagination and resize.
        let field = search_field(width, p.part == LookupPart::Results)
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&p.input)
                        .appearance(false)
                        .aria_label("全局搜索")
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
        let card = if let Some(answer) = self.ai_search_panel(cx) {
            search_panel(width)
                .h(px((height - 80.).clamp(152., 540.)))
                .child(answer)
        } else {
            self.results_card(p, generation, width, height, cx)
        };
        window_content()
            .relative()
            // The active InputState owns Enter (including IME confirmation).
            // Sharing DailyPalette would dispatch its AcceptMenu a second time.
            .key_context("DailyLookup")
            .track_focus(&self.focus)
            .capture_action(cx.listener(|app, _: &Dismiss, w, cx| {
                if app.lookup_composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                if app.ai_search_open() {
                    app.close_ai_search(cx);
                } else {
                    app.close_lookup(w, cx);
                }
            }))
            .capture_action(cx.listener(|app, _: &DrawerNext, _, cx| {
                if app.lookup_composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                app.cycle_lookup(false, cx)
            }))
            .capture_action(cx.listener(|app, _: &DrawerPrev, _, cx| {
                if app.lookup_composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                app.cycle_lookup(true, cx)
            }))
            .capture_action(cx.listener(|app, _: &PickPrev, _, cx| {
                if app.lookup_composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                app.step_hit(-1, cx)
            }))
            .capture_action(cx.listener(|app, _: &PickNext, _, cx| {
                if app.lookup_composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                app.step_hit(1, cx)
            }))
            .child(body)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .id("lookup-dismiss")
                            .on_click(cx.listener(|app, _, w, cx| app.close_lookup(w, cx))),
                    )
                    .child(field)
                    .child(card),
            )
    }

    fn results_card(
        &self,
        p: &Lookup,
        generation: Id,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut card = search_panel(width).p_2();
        let mut tools = row()
            .w_full()
            .flex_none()
            .items_center()
            .gap_1()
            .px_1()
            .h(px(40.))
            .child(
                control("lookup-scope")
                    .flex_1()
                    .min_w_0()
                    .justify_start()
                    .px_1()
                    .aria_label("切换全局搜索与本范围及可见子范围文档搜索")
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(if p.branch_docs {
                                format!("{}及子范围文档", self.shown.scope_label())
                            } else if self.shown.is_owner() {
                                "全部可见范围".to_owned()
                            } else {
                                self.shown.scope_label()
                            }),
                    )
                    .child(icon(Icon::Down, colors().muted))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.lookup_composing(cx) || app.ai_search_open() {
                            return;
                        }
                        if let Some(p) = app.lookup.as_mut().filter(|p| p.generation == generation)
                        {
                            p.branch_docs = !p.branch_docs;
                            app.query_lookup(Request::Search, cx);
                        }
                    })),
            );
        if p.offers_ai() {
            let count = p.chosen.len();
            tools = tools.child(
                control("ask-search")
                    .aria_label("AI 搜索，先预览选中的来源")
                    .gap_1()
                    .px_2()
                    .h(px(34.))
                    .when(p.part == LookupPart::Ask, |s| {
                        s.border_1()
                            .border_color(rgb(colors().focus))
                            .bg(rgb(colors().selected_tint))
                    })
                    .when(!p.can_ask(), |s| s.opacity(0.5))
                    .child(icon(Icon::Model, colors().accent))
                    .child(if count == 0 {
                        "AI 搜索".to_string()
                    } else {
                        format!("AI 搜索 · {count}")
                    })
                    .on_click(cx.listener(move |a, _, _, cx| a.ask_lookup(generation, cx))),
            );
        }
        card = card.child(tools);
        let show_commands =
            self.form.is_none() && !self.sending && p.query.starts_with(':') && height > 370.;
        if show_commands {
            let query = p.query.clone();
            if let Some(first) = palette::matches(&query).first() {
                card = card.child(
                    control("lookup-commands")
                        .w_full()
                        .h(px(32.))
                        .gap_2()
                        .child(icon(Icon::Command, colors().subtle))
                        .child(
                            div()
                                .truncate()
                                .flex_1()
                                .child(format!("在命令面板中查看 · {}", first.label(&self.shown))),
                        )
                        .child(chrome::key("Ctrl Shift P"))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if !app.lookup_matches(&query, cx) {
                                return;
                            }
                            app.close_lookup(w, cx);
                            app.open_panel(Panel::Actions, w, cx);
                            if app.palette.is_some() {
                                app.command_input
                                    .update(cx, |s, cx| s.set_value(query.clone(), w, cx));
                            }
                        })),
                );
            }
        }
        let detail = p.show_coverage;
        if detail {
            let scope = format!(
                "{}。会话仅查标题，不查草稿或外部邮件。AI 只接收你选择并确认的本范围材料。",
                p.coverage
            );
            card = card.child(
                div()
                    .id("coverage-details")
                    .max_h(px(68.))
                    .overflow_y_scroll()
                    .child(
                        caption(scope)
                            .whitespace_normal()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .px_2(),
                    ),
            );
        }
        let reserved = 170. + if show_commands { 32. } else { 0. } + if detail { 68. } else { 0. };
        let mut list = column()
            .id("lookup-results")
            .overflow_y_scroll()
            .max_h(px((height - reserved).clamp(56., 470.)))
            .track_scroll(&p.scroll);
        if p.hits.is_empty() {
            let text = if p.pending {
                "正在查找…"
            } else {
                p.warning.unwrap_or("已查内容没有匹配")
            };
            list = list.child(caption(text).whitespace_normal().px_2().py_3());
        }
        let mut prev = None;
        for (index, h) in p.hits.iter().enumerate() {
            let target = h.target;
            let (group, kind, label) = target.group();
            let active = p.selected == index;
            let mut block = column().flex_none();
            if prev != Some(group) {
                block = block.child(pane::group(label));
                prev = Some(group);
            }
            let number = target.id().map(|id| match target {
                Target::Work(_) => agenda::short_code(id),
                _ => format!("#{:.8}", id.to_string()),
            });
            let hint = format!(
                "{}\n{}{}",
                h.title,
                h.note,
                target.id().map(|id| format!("\n#{id}")).unwrap_or_default()
            );
            let entry = pane::entry_inline(
                ("search-result", index),
                kind,
                h.title.clone(),
                Some(h.note.clone()),
                active,
            )
            .flex_1()
            .min_w_0()
            .when_some(number.filter(|_| width > 500.), |e, code| {
                e.child(caption(code).flex_none().text_size(px(11.)))
            })
            .tooltip(move |w, cx| calendar::hover_note(&hint).build(w, cx))
            .on_click(
                cx.listener(move |a, _, w, cx| a.visit_hit(Some((generation, target)), w, cx)),
            );
            let mut line = row().w_full().items_center().gap_1().child(entry);
            if let Some(source) = p.source(target) {
                let included = p.chosen.contains(&source);
                let can_add = included || p.chosen.len() < MAX_SOURCES;
                let name = if included { "移除" } else { "加入" };
                line = line.child(
                    control(("include-source", index))
                        .h(px(if cfg!(target_os = "android") {
                            44.
                        } else {
                            34.
                        }))
                        .flex_none()
                        .min_w(px(60.))
                        .gap_1()
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(rgb(colors().accent))
                        .child(icon(
                            if included { Icon::Check } else { Icon::Plus },
                            colors().accent,
                        ))
                        .aria_label(format!("{name} AI 搜索来源 {}", h.title))
                        .when(included, |s| s.bg(rgb(colors().selected_tint)))
                        .when(!can_add, |s| s.opacity(0.45))
                        .when(active && p.part == LookupPart::Include, |s| {
                            s.border_1().border_color(rgb(colors().focus))
                        })
                        .child(name)
                        .on_click(
                            cx.listener(move |a, _, _, cx| a.choose_source(generation, target, cx)),
                        ),
                );
            } else if let Some(choice) = p.sources.get(&target) {
                let label = match choice {
                    Choice::OtherScope => "其他范围",
                    Choice::NoText => "正文不可用",
                    Choice::Ready(_) => unreachable!(),
                };
                line = line.child(caption(label).flex_none().text_size(px(11.)).px_1());
            }
            list = list.child(block.child(line));
        }
        let guide = if p.hits.is_empty() && !p.pending {
            "Esc 返回 · Tab 切换操作"
        } else if let Some(reason) = p.warning {
            reason
        } else if p.pending {
            "正在核对权限和版本…"
        } else if p.chosen.len() == MAX_SOURCES {
            "已选 6 项，请先移除再添加"
        } else if p.can_ask() {
            match p
                .hits
                .get(p.selected)
                .and_then(|h| p.sources.get(&h.target))
            {
                Some(Choice::OtherScope) => "切到所属范围后可加入",
                Some(Choice::NoText) => "正文不可读，无法加入",
                Some(Choice::Ready(_)) => match p.part {
                    LookupPart::Results => "Tab 选来源按钮 · 回车确认",
                    LookupPart::Include => "回车切换 · 不打开原件",
                    LookupPart::Ask => "回车预览 · 确认后才提问",
                    _ => "Tab 切换 · 回车确认",
                },
                None => "仅本地查找 · Tab 切换",
            }
        } else if cfg!(target_os = "android") {
            "仅本地查找 · 点按结果打开"
        } else {
            "↑ ↓ 选择　↵ 打开　Tab 切换"
        };
        let mut footer = row()
            .flex_none()
            .items_center()
            .gap_1()
            .pt_1()
            .px_1()
            .border_t_1()
            .border_color(rgb(colors().rule))
            .child(
                caption(guide)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.)),
            )
            .child(
                control("lookup-coverage")
                    .px_1()
                    .h(px(34.))
                    .text_size(px(12.))
                    .when(p.part == LookupPart::Coverage, |s| {
                        s.border_1().border_color(rgb(colors().focus))
                    })
                    .child(if p.show_coverage {
                        "收起范围"
                    } else if p.partial {
                        "部分可查 · 范围"
                    } else {
                        "查看范围"
                    })
                    .on_click(cx.listener(|a, _, _, cx| {
                        if let Some(p) = a.lookup.as_mut() {
                            p.show_coverage = !p.show_coverage;
                            cx.notify();
                        }
                    })),
            );
        if p.more.any() {
            footer = footer.child(
                control("more-hits")
                    .px_1()
                    .h(px(34.))
                    .text_size(px(12.))
                    .when(p.part == LookupPart::More, |s| {
                        s.border_1().border_color(rgb(colors().focus))
                    })
                    .child("更多结果")
                    .on_click(cx.listener(|a, _, _, cx| a.query_lookup(Request::Expand, cx))),
            );
        }
        card.child(list).child(footer)
    }
}
