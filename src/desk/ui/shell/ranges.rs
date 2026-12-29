//! Filtering is a board operation. Only the separate directory command navigates.
use super::*;
use crate::desk::schedule::{Choice, Selection};
use std::collections::HashSet;

impl Workbench {
    fn visible_branches(&self) -> Vec<usize> {
        let mut hidden = HashSet::new();
        let mut rows = vec![];
        for (i, scope) in self.shown.scopes.iter().enumerate() {
            if scope.home.is_some_and(|p| hidden.contains(&p)) {
                hidden.insert(scope.id);
            } else {
                if self.nav.ranges.collapsed.contains(&scope.id) {
                    hidden.insert(scope.id);
                }
                rows.push(i);
            }
        }
        rows
    }

    pub(super) fn range_rows(&self) -> Vec<(DrawerTarget, Reveal)> {
        let mut rows = vec![(DrawerTarget::Range(Choice::Open), Reveal::Navigation)];
        if self.nav.ranges.open {
            rows.extend(
                [Choice::All, Choice::Children, Choice::Reset]
                    .into_iter()
                    .filter(|c| {
                        *c != Choice::Children || self.nav.ranges.selection != Selection::All
                    })
                    .map(|c| (DrawerTarget::Range(c), Reveal::Navigation)),
            );
            rows.extend(
                self.visible_branches()
                    .into_iter()
                    .enumerate()
                    .map(|(i, j)| {
                        (
                            DrawerTarget::Range(Choice::Only(self.shown.scopes[j].id)),
                            Reveal::Branch(i),
                        )
                    }),
            );
        }
        rows
    }

    pub(in crate::desk::ui) fn focus_ranges(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.list_key() != Some(layout::ListKey::Schedule) || !self.shell_ready(cx) {
            return;
        }
        self.nav.ranges.open = true;
        if self.paper_space(self.viewport_width()) < pane::LIST_SPLIT {
            self.show_drawer(true, w, cx);
        } else {
            self.panels.hidden_lists.remove(&layout::ListKey::Schedule);
        }
        self.nav.ranges.keys = true;
        self.panels.drawer_target = Some(DrawerTarget::Range(Choice::Open));
        self.completing = None;
        cx.notify();
    }

    pub(super) fn choose_range(&mut self, choice: Choice, cx: &mut Context<Self>) {
        if self.list_key() != Some(layout::ListKey::Schedule) {
            return;
        }
        if self.sending
            || self.form.is_some()
            || self.nav.finding
            || self.shown.confirm
            || self.nav.multi
            || self.nav.shift.is_some()
            || self.room.editing()
            || self.lost_access()
            || self.offline.is_some()
        {
            self.notice = Some("请先完成当前操作，再筛选工作范围。".into());
            cx.notify();
            return;
        }
        let r = &mut self.nav.ranges;
        self.completing = None;
        let desk = &self.shown;
        match choice {
            Choice::Open => r.open = !r.open,
            Choice::All => r.set(Selection::All, false),
            Choice::Reset => r.set(Selection::Current, false),
            Choice::Children => {
                if r.selection != Selection::All {
                    r.set(r.selection.clone(), !r.descendants);
                }
            }
            Choice::Only(id) | Choice::Toggle(id) | Choice::Expand(id, _) => {
                if !desk.scopes.iter().any(|s| s.id == id) {
                    return;
                }
                match choice {
                    Choice::Expand(_, true) => {
                        r.collapsed.remove(&id);
                    }
                    Choice::Expand(_, false) => {
                        r.collapsed.insert(id);
                    }
                    Choice::Only(_) => r.set(Selection::Homes(HashSet::from([id])), r.descendants),
                    _ => r.toggle(id, desk),
                }
            }
        }
        if !matches!(choice, Choice::Open | Choice::Expand(..)) {
            self.sync_schedule();
            let keep = self.shown.focus.is_some_and(|id| {
                self.agenda_rows()
                    .iter()
                    .any(|r| r.item.id == id && self.week_matches(r))
            });
            if !keep {
                Arc::make_mut(&mut self.shown).focus = None;
                self.panels.segment_focus = None;
            }
            self.panels.parallel_focus = None;
            if !keep || self.nav.calendar_details != navigation::CalendarDetails::Work {
                self.nav.calendar_details = navigation::CalendarDetails::Date;
            }
        }
        cx.notify();
    }

    fn range_button(
        &self,
        choice: Choice,
        button: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.drawer_mark(
            DrawerTarget::Range(choice),
            button.on_click(cx.listener(move |a, _, _, cx| {
                a.nav.ranges.keys = false;
                a.choose_range(choice, cx);
                cx.stop_propagation();
            })),
        )
    }

    pub(super) fn range_filter(&self, cx: &mut Context<Self>) -> Div {
        let ranges = &self.nav.ranges;
        let desk = &self.shown;
        let title = match &ranges.selection {
            Selection::Current => desk.scope_label().to_string(),
            Selection::All => "全部可见范围".to_string(),
            Selection::Homes(ids) if ids.len() == 1 => desk
                .scopes
                .iter()
                .find(|s| ids.contains(&s.id))
                .map_or_else(
                    || "范围已失效".to_string(),
                    |s| agenda::scope_name(desk, s.id),
                ),
            Selection::Homes(ids) => format!("已选 {} 个范围", ids.len()),
        };
        let count = self
            .agenda_rows()
            .iter()
            .filter(|r| !r.item.inbox && self.week_matches(r))
            .count();
        let hint = if ranges.descendants {
            "包含下级"
        } else if ranges.filtered() {
            "按实际归属"
        } else {
            "当前范围"
        };
        let target = DrawerTarget::Link(DrawerLink::Directory);
        let dir = self.drawer_mark(
            target,
            control("schedule-directory")
                .text_size(px(12.))
                .child("管理目录")
                .on_click(cx.listener(move |a, _, w, cx| a.activate_drawer_target(target, w, cx))),
        );
        let summary = if ranges.waiting() {
            if self.room.inventory_error.is_some() {
                "范围暂不可用 · 可还原".into()
            } else {
                "正在更新范围…".into()
            }
        } else {
            format!("{count} 项工作 · {hint}")
        };
        let main = pane::entry("range-open", Icon::Folder, title, Some(summary), false)
            .child(icon(
                if ranges.open { Icon::Down } else { Icon::Right },
                colors().muted,
            ))
            .tooltip(|w, cx| Tooltip::new("筛选工作范围  Ctrl+Shift+F").build(w, cx));
        let panel = column()
            .gap_0()
            .child(
                row()
                    .justify_between()
                    .child(
                        pane::group("工作范围")
                            .id("range-group")
                            .cursor_pointer()
                            .on_click(cx.listener(|a, _, _, cx| a.choose_range(Choice::Open, cx))),
                    )
                    .child(dir),
            )
            .child(self.range_button(Choice::Open, main, cx));
        if !ranges.open {
            return panel.flex_none();
        }
        let mut tools = row().gap_0().justify_between().py_1().flex_none();
        for (key, action, name, active) in [
            (
                "all",
                Choice::All,
                "全部",
                ranges.selection == Selection::All,
            ),
            ("children", Choice::Children, "含下级", ranges.descendants),
            ("reset", Choice::Reset, "还原", !ranges.filtered()),
        ] {
            let children = action == Choice::Children;
            if children && ranges.selection == Selection::All {
                continue;
            }
            let button = control(key)
                .gap(px(3.))
                .px(px(6.))
                .text_size(px(12.))
                .aria_selected(active)
                .when(active, |b| {
                    b.bg(rgb(colors().hover)).text_color(rgb(colors().text))
                })
                .when(children, |b| b.child(tick(active, false)))
                .child(name);
            tools = tools.child(self.range_button(action, button, cx));
        }
        let mut counts = HashMap::<Id, usize>::new();
        if let Some(env) = self
            .room
            .visible_env(desk)
            .filter(|e| e.editable && desk.is_owner() && desk.session_id().is_none())
        {
            for item in env.items.iter().filter(|i| !i.inbox) {
                *counts.entry(item.home).or_default() += 1;
            }
        } else {
            for r in &desk.view.rows {
                if !r.item.inbox {
                    *counts.entry(r.item.home).or_default() += 1;
                }
            }
        }
        let rows = self.visible_branches();
        let depths = self.scope_depths();
        let branches = desk
            .scopes
            .iter()
            .filter_map(|s| s.home)
            .collect::<HashSet<_>>();
        let visible_height = rows.len() as f32 * pane::ROW_HEIGHT;
        let tree = uniform_list(
            "range-tree",
            rows.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let j = *rows.get(i)?;
                        let s = app.shown.scopes.get(j)?;
                        let id = s.id;
                        let r = &app.nav.ranges;
                        let selected = r.selection.contains(id, app.shown.scope);
                        let included = !selected
                            && app
                                .schedule()
                                .homes
                                .is_some_and(|scope| scope.contains(&id));
                        let mut line = row()
                            .w_full()
                            .h(px(pane::ROW_HEIGHT))
                            .gap_0()
                            .pl(px(depths[j].min(4) as f32 * 10.));
                        if branches.contains(&id) {
                            let closed = r.collapsed.contains(&id);
                            let button = control(("expand-range", j))
                                .px_0()
                                .w(px(24.))
                                .justify_center()
                                .aria_label(if closed {
                                    "展开下级"
                                } else {
                                    "折叠下级"
                                })
                                .child(icon(
                                    if closed { Icon::Right } else { Icon::Down },
                                    colors().subtle,
                                ));
                            line = line.child(app.range_button(
                                Choice::Expand(id, closed),
                                button,
                                cx,
                            ));
                        } else {
                            line = line.child(div().w(px(24.)).flex_none());
                        }
                        let square = tick(selected, included);
                        let check = control(("check-range", j))
                            .px_0()
                            .justify_center()
                            .w(px(26.))
                            .aria_label(format!("多选 {}", s.name))
                            .aria_selected(selected)
                            .child(square)
                            .tooltip(|w, cx| Tooltip::new("多选范围 · 空格").build(w, cx));
                        let path = scope_caption(&app.shown, id);
                        let title = control(("pick-range", j))
                            .px(px(5.))
                            .min_w_0()
                            .flex_1()
                            .aria_selected(selected)
                            .aria_label(path.clone())
                            .when(selected || included, |b| {
                                b.font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(colors().text))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.))
                                    .child(s.name.clone()),
                            )
                            .child(caption(
                                counts.get(&id).copied().unwrap_or_default().to_string(),
                            ))
                            .tooltip(move |w, cx| {
                                Tooltip::new(format!("只看此范围 · {path}")).build(w, cx)
                            });
                        Some(
                            line.child(app.range_button(Choice::Toggle(id), check, cx))
                                .child(app.range_button(Choice::Only(id), title, cx)),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&ranges.scroll)
        .min_h_0()
        .flex_1();
        panel
            .flex_1()
            .min_h_0()
            .max_h(px(visible_height + 126.))
            .child(tools)
            .child(tree)
    }
}

fn tick(selected: bool, included: bool) -> Div {
    div()
        .size(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(if selected || included {
            colors().accent
        } else {
            colors().border
        }))
        .when(selected, |d| {
            d.bg(rgb(colors().ink))
                .child(crate::icons::icon_at(Icon::Check, colors().inverse, 12.))
        })
        .when(included, |d| {
            d.child(div().h(px(2.)).w(px(8.)).bg(rgb(colors().accent)))
        })
}
