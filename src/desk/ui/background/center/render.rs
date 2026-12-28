use super::*;

impl Center {
    fn rows<'a>(&'a self, desk: &'a Desk) -> Result<&'a [Row], &'static str> {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        if self.source == SourceView::Agents {
            let history = &self.history;
            if history.requested_from.as_ref() != Some(&Observation::capture(desk)) {
                return Err("正在核对 Agent 历史…");
            }
            if history.failed {
                return Err("未能读取 Agent 历史，请刷新重试。");
            }
            return Ok(&history.rows);
        }
        Ok(&desk.view.rows)
    }

    pub(super) fn clear_position(&mut self) {
        self.choose(None);
        self.order.clear();
        self.limit = PAGE_SIZE;
        self.scroll = ScrollHandle::new();
    }
}

impl Workbench {
    fn reset_center(&mut self, source: SourceView, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.background.center.as_mut()
            && p.can_leave(cx)
        {
            p.source = source;
            p.segment = Segment::All;
            p.query.update(cx, |query, cx| query.set_value("", w, cx));
            p.clear_position();
            #[cfg(target_os = "linux")]
            {
                self.background.recovery = None;
            }
            w.focus(&self.focus, cx);
            self.sync_center(cx);
        }
        cx.notify();
    }

    pub(super) fn center_tools(
        &self,
        panel: &Center,
        expanded_labels: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let history = panel.source == SourceView::Agents;
        let label = if history {
            "返回当前范围"
        } else {
            "Agent 历史"
        };
        let mut switch = control("center-switch")
            .px_1()
            .gap_1()
            .text_size(px(12.))
            .aria_label(label)
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx))
            .child(icons::icon_at(
                if history { Icon::List } else { Icon::History },
                colors().muted,
                15.,
            ));
        if expanded_labels {
            switch = switch.child(label);
        }
        let mut bar = row()
            .flex_none()
            .gap_1()
            .text_size(px(12.))
            .child(switch.on_click(cx.listener(move |app, _, w, cx| {
                let source = if history {
                    SourceView::Scope
                } else {
                    SourceView::Agents
                };
                app.reset_center(source, w, cx);
            })));
        if !self.sending || self.live.is_some() {
            bar = bar.child(
                control("center-refresh")
                    .px_1()
                    .child(if self.offline.is_some() && self.live.is_none() {
                        "重连"
                    } else {
                        "刷新"
                    })
                    .on_click(cx.listener(|app, _, w, cx| {
                        if app.sending && app.live.is_none() {
                            return;
                        }
                        #[cfg(any(target_os = "linux", target_os = "android"))]
                        if let Some(p) = app.background.center.as_mut() {
                            p.history = History::default();
                            #[cfg(target_os = "linux")]
                            {
                                app.background.recovery = None;
                            }
                        }
                        if app.offline.is_some() && app.live.is_none() {
                            app.reconnect(w, cx);
                        } else {
                            app.request(None, w, cx);
                            app.poll_background(cx);
                        }
                    })),
            );
        }
        bar.child(
            control("center-close")
                .px_1()
                .child(icon(Icon::Close, colors().subtle))
                .aria_label("关闭任务中心")
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("关闭 · Esc").build(w, cx)
                })
                .on_click(cx.listener(|app, _, w, cx| app.close_center(w, cx))),
        )
    }

    fn center_header(
        &self,
        panel: &Center,
        entries: Option<&[Entry<'_>]>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let label = if panel.source == SourceView::Agents {
            "Agent 历史"
        } else {
            "任务中心"
        };
        let search = row()
            .flex_1()
            .min_w_0()
            .children(entries.map(|rows| self.center_filter(panel, rows, cx)))
            .justify_between()
            .child(
                div().min_w_0().flex_1().max_w(px(234.)).child(
                    Input::new(&panel.query)
                        .bg(rgb(colors().field))
                        .disabled(panel.editing_review(cx))
                        .aria_label("查找执行记录，按工作、归属、执行者或编号搜索")
                        .h(px(30.))
                        .w_full(),
                ),
            );
        if width < 560. {
            return column()
                .flex_none()
                .child(pane::header(label).child(self.center_tools(panel, false, cx)))
                .child(search.flex_none().px_3().py_1());
        }
        pane::bar()
            .child(title(label).text_size(px(15.)).flex_none())
            .child(search)
            .child(self.center_tools(panel, width >= 650., cx))
    }

    pub(super) fn center_signals(&self, p: &Center, cx: &mut Context<Self>) -> Option<Div> {
        let mut signals = row()
            .flex_wrap()
            .gap_2()
            .px_4()
            .py_1()
            .flex_none()
            .border_b_1()
            .border_color(rgb(colors().rule));
        let mut any = false;
        if let Some(reason) = self.center_blocker() {
            signals = signals.child(caption(reason).text_color(rgb(colors().amber)));
            any = true;
        }
        if let Some(message) = &p.message {
            signals = signals.child(caption(message.clone()).text_color(rgb(colors().amber)));
            any = true;
        }
        if p.submitting && !self.sending {
            if let Some(error) = self.error.as_ref() {
                signals = signals.child(caption(error.clone()).text_color(rgb(colors().red)));
                any = true;
            } else if let Some(notice) = self.notice.as_ref() {
                signals = signals.child(caption(notice.clone()));
                any = true;
            }
        }
        if p.editing_review(cx) && !self.sending {
            signals = signals
                .child(
                    control("review-copy")
                        .child("复制意见")
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(p) = &app.background.center {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                    p.feedback.read(cx).value().to_string(),
                                ));
                            }
                        })),
                )
                .child(
                    control("review-discard")
                        .child("舍弃意见")
                        .on_click(cx.listener(|app, _, w, cx| {
                            if let Some(p) = app.background.center.as_mut() {
                                p.feedback.update(cx, |s, cx| s.set_value("", w, cx));
                                p.confirming = None;
                                p.message = None;
                                p.submitting = false;
                                w.focus(&app.focus, cx);
                                cx.notify();
                            }
                        })),
                );
            any = true;
        }
        if self.shown.agent_approval().is_some() && self.live.is_some() {
            signals = signals.child(
                control("center-approval")
                    .child("返回会话核对工具请求")
                    .on_click(cx.listener(|app, _, w, cx| app.close_center(w, cx))),
            );
            any = true;
        }
        if let Some(pending) = self.shown.pending_write() {
            let id = pending.id().to_string();
            signals = signals.child(
                control("center-receipt")
                    .child(format!("查看请求 {}…", &id[..8]))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.close_center(w, cx);
                        if app.background.center.is_some() {
                            return;
                        }
                        if app.shown.pending_write() != Some(pending) {
                            app.notice = Some("待核对的请求已变化，请查看最新回执。".into());
                        }
                        app.open_activity(w, cx);
                    })),
            );
            any = true;
        }
        any.then_some(signals)
    }

    pub(super) fn center_entries<'a>(&self, rows: &'a [Row], source: SourceView) -> Vec<Entry<'a>> {
        let entries = Viewer::at(&self.shown).entries(rows, source);
        #[cfg(target_os = "linux")]
        if source == SourceView::Scope
            && let Some(snapshot) = self.background.snapshot(&self.shown)
        {
            let mut entries = entries;
            for entry in &mut entries {
                entry.device = snapshot.entries.get(&entry.key()).copied();
            }
            return entries;
        }
        entries
    }

    fn matching_entries<'a>(
        &'a self,
        p: &'a Center,
        cx: &App,
    ) -> Result<Vec<Entry<'a>>, &'static str> {
        if p.source == SourceView::Agents
            && (self.offline.is_some() || self.sending && self.live.is_none())
        {
            return Err("此时不能核对独立历史，请稍后刷新。");
        }
        let mut entries = self.center_entries(p.rows(&self.shown)?, p.source);
        let needle = p.query.read(cx).value().trim().to_lowercase();
        if !needle.is_empty() {
            entries.retain(|e| self.matches_entry(*e, p.source, &needle));
        }
        if p.expanded.is_some() && !p.order.is_empty() {
            let positions: HashMap<_, _> =
                p.order.iter().enumerate().map(|(n, k)| (*k, n)).collect();
            entries.sort_by_key(|e| positions.get(&e.key()).copied().unwrap_or(usize::MAX));
        }
        Ok(entries)
    }

    fn center_filter(&self, p: &Center, entries: &[Entry<'_>], cx: &mut Context<Self>) -> Div {
        use gpui_kit::component::{
            Sizable as _,
            button::{Button, ButtonVariants as _},
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        // Preserve all visible conditions and counts in one menu. The active
        // segment remains visible even when the query reduces its count to 0.
        let mut options = Vec::new();
        let counted = self.review_count().is_some();
        let mine = entries.iter().filter(|e| e.mine).count();
        for (segment, name) in [
            (Segment::All, "全部"),
            (Segment::Mine, "待我复核"),
            (Segment::Live, "执行中"),
            #[cfg(target_os = "linux")]
            (Segment::Device, "本机待核对"),
            (Segment::Review, "待复核"),
            (Segment::Attention, "退回与异常"),
            (Segment::Done, "已通过"),
        ] {
            if segment == Segment::Mine && p.source != SourceView::Scope {
                continue;
            }
            #[cfg(target_os = "linux")]
            if segment == Segment::Device
                && p.segment != segment
                && (p.source != SourceView::Scope
                    || self.background.snapshot(&self.shown).is_none())
            {
                continue;
            }
            let count = entries.iter().filter(|e| e.accepts(segment)).count();
            let active = p.segment == segment;
            if !active && segment == Segment::Review && counted && count == mine {
                continue;
            }
            if !active
                && count == 0
                && !matches!(segment, Segment::Mine | Segment::All | Segment::Live)
            {
                continue;
            }
            let label = if segment == Segment::Mine && !counted {
                format!("{name} —")
            } else {
                format!("{name} {count}")
            };

            options.push((segment, label));
        }
        let active = p.segment;
        let source = p.source;
        let query = p.query.clone();
        let current = options
            .iter()
            .find(|(segment, _)| *segment == active)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| "全部".into());
        let view = cx.weak_entity();
        div().flex_none().child(
            Button::new("center-filter")
                .small()
                .ghost()
                .label(current)
                .dropdown_caret(true)
                .tooltip("按执行状态筛选，数量仅统计当前搜索结果")
                .dropdown_menu(move |mut menu, w, _| {
                    menu = menu
                        .scrollable(true)
                        .max_h(w.viewport_size().height - px(64.));
                    for (segment, label) in &options {
                        let segment = *segment;
                        let view = view.clone();
                        let query = query.clone();
                        menu = menu.item(
                            PopupMenuItem::new(label.clone())
                                .checked(active == segment)
                                .on_click(move |_, w, cx| {
                                    let _ = view.update(cx, |app, cx| {
                                        if let Some(p) = app.background.center.as_mut()
                                            && p.query == query
                                            && p.source == source
                                            && p.segment != segment
                                            && p.can_leave(cx)
                                        {
                                            p.segment = segment;
                                            p.clear_position();
                                            #[cfg(target_os = "linux")]
                                            {
                                                app.background.recovery = None;
                                            }
                                            w.focus(&app.focus, cx);
                                        }
                                        cx.notify();
                                    });
                                }),
                        );
                    }
                    menu
                }),
        )
    }

    fn fold_center(&mut self, folded: bool, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.background.center.as_mut()
            && p.expanded.is_some()
            && p.folded != folded
            && p.can_leave(cx)
        {
            p.folded = folded;
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub(super) fn center_toggle(&self, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        pane::toggle(
            "center-inspector",
            pane::Role::Inspect,
            open,
            if open {
                "收起执行详情 F4"
            } else {
                "展开执行详情 F4"
            },
        )
        .on_click(cx.listener(move |app, _, w, cx| {
            cx.stop_propagation();
            app.fold_center(open, w, cx)
        }))
    }

    fn queue_body(&self, p: &Center, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let split = width >= SPLIT;
        let main = row().items_stretch().min_h_0().flex_1().gap_0();
        let mut entries = match self.matching_entries(p, cx) {
            Ok(rows) => rows,
            Err(error) => {
                return main.child(
                    column()
                        .flex_1()
                        .child(self.center_header(p, None, width, cx))
                        .children(self.center_signals(p, cx))
                        .child(caption(error).p_5()),
                );
            }
        };
        let selected = entries
            .iter()
            .copied()
            .find(|e| Some(e.key()) == p.expanded && e.accepts(p.segment));
        let detail_width = detail_width(self.viewport_width());
        let list_width = if split && !p.folded && selected.is_some() {
            width - detail_width
        } else {
            width
        };
        let mut list = column()
            .flex_1()
            .child(self.center_header(p, Some(&entries), list_width, cx))
            .children(self.center_signals(p, cx));
        if p.source == SourceView::Agents {
            let label = if cfg!(any(target_os = "linux", target_os = "android"))
                && self.shown.is_owner()
                && self.shown.session_id().is_none()
            {
                "所有可见项目 · 各工作最近一次 Agent 执行".to_owned()
            } else {
                "当前授权范围 · 各工作最近一次 Agent 执行".to_owned()
            };
            #[cfg(any(target_os = "linux", target_os = "android"))]
            let label = if let Some(at) = p.history.loaded {
                format!(
                    "{label} · 独立读取 {}",
                    at.with_timezone(&self.shown.zone).format("%H:%M")
                )
            } else {
                label
            };
            list = list.child(caption(label).px_5().py_1());
        }
        if !p.query.read(cx).value().trim().is_empty() {
            list = list.child(
                row()
                    .flex_wrap()
                    .px_5()
                    .child(caption(format!(
                        "搜索匹配 {} 项 · 标签仅统计匹配结果",
                        entries.len()
                    )))
                    .child(
                        control("center-reset-query")
                            .child("清空搜索")
                            .text_color(rgb(colors().accent))
                            .on_click(cx.listener(|app, _, w, cx| {
                                if let Some(p) = app.background.center.as_mut()
                                    && p.can_leave(cx)
                                {
                                    p.query.update(cx, |query, cx| query.set_value("", w, cx));
                                    p.clear_position();
                                    w.focus(&app.focus, cx);
                                    cx.notify();
                                }
                            })),
                    ),
            );
        }
        #[cfg(target_os = "linux")]
        if p.segment == Segment::Device && self.background.snapshot(&self.shown).is_none() {
            return main
                .child(list.child(caption("暂无本机观察，切回「全部」可看共享记录。").p_4()));
        }
        entries.retain(|e| e.accepts(p.segment));
        if selected.is_none() && p.expanded.is_some() {
            list = list.child(
                caption("原记录已变化或移出当前筛选，请重新选择。")
                    .text_color(rgb(colors().amber))
                    .px_5(),
            );
        }
        let mut rows = column()
            .id("job-list")
            .track_scroll(&p.scroll)
            .overflow_y_scroll()
            .flex_1()
            .min_h_0();
        if entries.is_empty() {
            rows = rows.child(
                column()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .px_5()
                    .gap_2()
                    .child(icon(Icon::Run, colors().muted))
                    .child(
                        title(self.shown.scope_label())
                            .text_size(px(14.))
                            .max_w_full()
                            .truncate(),
                    )
                    .child(
                        caption(
                            if self.offline.is_some()
                                || (self.sending && self.live.is_none())
                                || self.shown.write_needs_refresh()
                            {
                                "上次观察没有符合条件的执行。"
                            } else if !p.query.read(cx).value().trim().is_empty() {
                                "此列表没有匹配的工作，请换个关键词。"
                            } else if p.segment == Segment::Mine {
                                "当前范围没有待本人复核的执行。"
                            } else if p.source == SourceView::Agents && p.segment == Segment::All {
                                "可见范围内暂无 Agent 执行。可返回任务中心查看人工执行。"
                            } else {
                                "此列表暂无符合条件的执行。"
                            },
                        )
                        .whitespace_normal(),
                    ),
            );
        }
        if entries.is_empty() && (p.segment != Segment::All || p.source == SourceView::Agents) {
            rows =
                rows.child(
                    row().child(button("center-reset", "当前范围 · 查看全部").on_click(
                        cx.listener(|app, _, w, cx| {
                            app.reset_center(SourceView::Scope, w, cx);
                        }),
                    )),
                );
        }
        for e in entries.iter().take(p.limit) {
            rows = rows.child(self.center_card(
                *e,
                p.source,
                Some(e.key()) == p.expanded,
                list_width,
                cx,
            ));
        }
        if entries.len() > p.limit {
            rows = rows.child(
                button(
                    "center-more",
                    format!("继续查看 · 余 {} 项", entries.len() - p.limit),
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    if let Some(p) = app.background.center.as_mut() {
                        p.limit = p.limit.saturating_add(PAGE_SIZE);
                        cx.notify();
                    }
                })),
            );
        }
        list = list.child(rows);
        let reopen = selected.is_some() && p.folded;
        if height > 570. || reopen {
            let mut foot = pane::footer();
            if height > 570. {
                let context = if p.source == SourceView::Scope {
                    let scope = self.shown.scope_label();
                    self.background
                        .observed_time(&self.shown)
                        .map(|at| format!("{scope}  ·  上次核对 {at}"))
                        .unwrap_or(scope)
                } else {
                    "仅显示当前可核实的记录".to_owned()
                };
                foot = foot.child(caption(context).flex_1().truncate());
                if list_width > 485. {
                    foot = foot.child(caption(if entries.is_empty() {
                        "/ 筛选记录"
                    } else {
                        "↑ ↓ 选择    ↵ 定位    / 筛选记录"
                    }));
                }
            }
            if reopen {
                foot = foot.justify_end().child(self.center_toggle(false, cx));
            }
            list = list.child(foot);
        }
        if let Some(e) = selected.filter(|_| !p.folded) {
            let details = self.center_details(e, p, !split, cx);
            if !split {
                return main.child(details.flex_1());
            }
            main.child(list)
                .child(pane::frame(pane::Role::Inspect, detail_width).child(details.flex_1()))
        } else {
            main.child(list)
        }
    }

    pub(super) fn center_choose(
        &mut self,
        target: Option<RunKey>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.background.center.as_ref() else {
            return;
        };
        let (key, order) = if let Some(target) = target {
            let Ok(rows) = self.matching_entries(p, cx) else {
                return;
            };
            let Some(e) = rows
                .iter()
                .find(|e| e.key() == target && e.accepts(p.segment))
            else {
                return;
            };
            (
                Some((target, e.row.item.rev)),
                rows.iter().map(Entry::key).collect(),
            )
        } else {
            (None, vec![])
        };
        if let Some(p) = self.background.center.as_mut()
            && p.can_leave(cx)
        {
            p.choose(key);
            p.order = order;
            #[cfg(target_os = "linux")]
            {
                self.background.recovery = None;
            }
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub(super) fn center_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.background.center.as_ref() else {
            return;
        };
        let Ok(mut entries) = self.matching_entries(panel, cx) else {
            return;
        };
        entries.retain(|e| e.accepts(panel.segment));
        if entries.is_empty() {
            return;
        }
        let at = entries.iter().position(|e| Some(e.key()) == panel.expanded);
        if key == "enter" {
            if let Some(i) = at {
                let e = entries[i];
                if self.navigation_blocker().is_none() {
                    self.open_run(e.row.item.home, e.row.item.id, e.run.id, w, cx);
                }
                return;
            }
            if panel.expanded.is_some() {
                return;
            }
        }
        let i = match (key, at) {
            ("up", Some(i)) => i.saturating_sub(1),
            ("down", Some(i)) => (i + 1).min(entries.len() - 1),
            _ => 0,
        };
        let next = entries[i].key();
        self.center_choose(Some(next), w, cx);
        if let Some(p) = self.background.center.as_mut()
            && p.expanded == Some(next)
        {
            p.limit = p.limit.max(i + 1);
            p.scroll.scroll_to_top_of_item(i);
        }
    }

    pub(in crate::desk::ui) fn center_paper(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let panel = self.background.center.as_ref().expect("task center");
        self.queue_body(panel, self.chat_width(width), height, cx)
    }

    fn center_shortcut(&self, cx: &mut Context<Self>) -> bool {
        if self
            .background
            .center
            .as_ref()
            .is_some_and(|p| p.composing(cx))
        {
            cx.propagate();
            false
        } else {
            cx.stop_propagation();
            true
        }
    }
    pub(in crate::desk::ui) fn center_view(
        &self,
        body: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let room = self.chat_width(width);
        let root = self
            .background_root(cx)
            .capture_action(cx.listener(|app, _: &Find, w, cx| {
                if !app.center_shortcut(cx) {
                    return;
                }
                app.perform(Task::Find, w, cx);
            }))
            .capture_action(cx.listener(|app, _: &PickScope, w, cx| {
                if !app.center_shortcut(cx) {
                    return;
                }
                if app.begin_shell_navigation(w, cx) {
                    app.open_scopes(w, cx);
                }
            }))
            .on_key_down(cx.listener(move |app, e: &gpui_kit::KeyDownEvent, w, cx| {
                if app.panels.drawer {
                    let key = e.keystroke.key.as_str();
                    if key == "escape" && !e.is_held {
                        app.dismiss_drawer(w, cx);
                    } else if key == "tab" && e.keystroke.modifiers.shift {
                        app.drawer_key("backtab", e.is_held, w, cx);
                    } else if !e.keystroke.modifiers.modified() {
                        app.drawer_key(key, e.is_held, w, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                if let Some(p) = app.background.center.as_ref()
                    && p.composing(cx)
                {
                    return;
                }
                if e.keystroke.key == "escape" && !e.is_held {
                    #[cfg(target_os = "linux")]
                    if app.background.recovery.take().is_some() {
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if let Some(p) = app.background.center.as_mut()
                        && p.confirming.take().is_some()
                    {
                        cx.notify();
                    } else if room < SPLIT
                        && app
                            .background
                            .center
                            .as_ref()
                            .is_some_and(|p| p.expanded.is_some() && !p.folded)
                    {
                        app.center_choose(None, w, cx);
                    } else {
                        app.close_center(w, cx);
                    }
                } else if e.keystroke.key == "f4" && !e.keystroke.modifiers.modified() && !e.is_held
                {
                    if let Some(p) = app.background.center.as_ref() {
                        if p.expanded.is_some() {
                            app.fold_center(!p.folded, w, cx);
                        } else {
                            app.center_key("down", w, cx);
                        }
                    }
                } else if !app.focus.is_focused(w) {
                    // Text fields must receive ordinary keystrokes as well as
                    // paste and IME commits. Only consume list navigation here.
                    return;
                } else if !e.keystroke.modifiers.modified() {
                    match e.keystroke.key.as_str() {
                        "up" | "down" | "enter" if !e.is_held || e.keystroke.key != "enter" => {
                            app.center_key(&e.keystroke.key, w, cx)
                        }
                        "/" => {
                            if let Some(p) = app.background.center.as_ref() {
                                if room < SPLIT && p.expanded.is_some() && !p.folded {
                                    app.center_choose(None, w, cx);
                                }
                                if let Some(p) = app.background.center.as_ref()
                                    && !p.editing_review(cx)
                                    && (room >= SPLIT || p.expanded.is_none() || p.folded)
                                {
                                    p.query.update(cx, |input, cx| input.focus(w, cx));
                                }
                            }
                        }
                        _ => return,
                    }
                } else {
                    return;
                }
                cx.stop_propagation();
            }))
            .child(self.header(width, cx))
            .child(body);
        self.decorate_navigation(root, width, height, false, cx)
    }
}
