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
        self.visible_branches()
            .into_iter()
            .enumerate()
            .map(|(i, j)| {
                (
                    DrawerTarget::Range(Choice::Only(self.shown.scopes[j].id)),
                    Reveal::Branch(i),
                )
            })
            .collect()
    }

    pub(in crate::desk::ui) fn focus_ranges(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.list_key() != Some(layout::ListKey::Schedule) || !self.shell_ready(cx) {
            return;
        }
        if self.paper_space(self.viewport_width()) < pane::LIST_SPLIT {
            self.show_drawer(true, w, cx);
        } else {
            self.panels.hidden_lists.remove(&layout::ListKey::Schedule);
        }
        self.nav.ranges.keys = true;
        self.panels.drawer_target = self.range_rows().first().map(|r| r.0);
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
            Choice::None => r.set(Selection::Homes(HashSet::new()), false),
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
                    Choice::Only(_) => r.set(Selection::Homes(HashSet::from([id])), false),
                    _ => r.toggle(id, desk),
                }
            }
        }
        if !matches!(choice, Choice::Expand(..)) {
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

    fn range_actions(&self, cx: &mut Context<Self>) -> Div {
        use gpui_kit::component::{
            Sizable as _,
            button::{Button, ButtonVariants as _},
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        let owner = cx.weak_entity();
        let r = &self.nav.ranges;
        let children = r.descendants;
        let include = !r.empty() && r.selection != Selection::All;
        div().flex_none().child(
            Button::new("range-actions")
                .small()
                .ghost()
                .child(crate::icons::icon_at(
                    crate::icons::Icon::More,
                    colors().subtle,
                    18.,
                ))
                .tooltip("工作范围选项 · Ctrl+Shift+F 选择范围")
                .dropdown_menu(move |mut menu, w, _| {
                    menu = menu
                        .scrollable(true)
                        .max_h(w.viewport_size().height - px(64.));
                    for (choice, label) in [
                        (Choice::All, "显示全部"),
                        (Choice::None, "隐藏全部"),
                        (Choice::Children, "包含所选范围的下级"),
                        (Choice::Reset, "还原当前范围"),
                    ] {
                        if !include && choice == Choice::Children {
                            continue;
                        }
                        let view = owner.clone();
                        let mut item = PopupMenuItem::new(label);
                        if choice == Choice::Children {
                            item = item.checked(children);
                        }
                        menu = menu.item(item.on_click(move |_, _, cx| {
                            let _ = view.update(cx, |app, cx| app.choose_range(choice, cx));
                        }));
                    }
                    let view = owner.clone();
                    menu.separator()
                        .item(PopupMenuItem::new("管理目录…").on_click(move |_, w, cx| {
                            let _ = view.update(cx, |app, cx| {
                                app.activate_drawer_target(
                                    DrawerTarget::Link(DrawerLink::Directory),
                                    w,
                                    cx,
                                )
                            });
                        }))
                        .separator()
                        .label("Alt 点按名称只看一项")
                }),
        )
    }

    pub(super) fn range_filter(&self, cx: &mut Context<Self>) -> Div {
        let ranges = &self.nav.ranges;
        let rows = self.visible_branches();
        let depths = self.scope_depths();
        let branches = self
            .shown
            .scopes
            .iter()
            .filter_map(|s| s.home)
            .collect::<HashSet<_>>();
        let height = if cfg!(target_os = "android") {
            44.
        } else {
            29.
        };
        let mut max = rows.len() as f32 * height + 34.;
        let mut panel = column().gap_0().child(
            row()
                .flex_none()
                .h(px(34.))
                .justify_between()
                .child(pane::group("工作范围"))
                .child(self.range_actions(cx)),
        );
        if ranges.empty() || ranges.waiting() {
            max += 34.;
            let hint = if ranges.empty() {
                "已全部隐藏"
            } else if self.room.inventory_error.is_some() {
                "范围暂不可用"
            } else {
                "正在更新…"
            };
            panel = panel.child(
                row()
                    .flex_none()
                    .h(px(34.))
                    .justify_between()
                    .pl(px(9.))
                    .child(caption(hint))
                    .when(ranges.empty(), |d| {
                        d.child(
                            control("show-all-ranges")
                                .text_color(rgb(colors().accent))
                                .child("显示全部")
                                .on_click(
                                    cx.listener(|app, _, _, cx| app.choose_range(Choice::All, cx)),
                                ),
                        )
                    }),
            );
        }
        let tree =
            uniform_list(
                "range-tree",
                rows.len(),
                cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            let j = *rows.get(i)?;
                            let s = app.shown.scopes.get(j)?;
                            let id = s.id;
                            let r = &app.nav.ranges;
                            let checked = r.selection.contains(id, app.shown.scope)
                                || (r.descendants
                                    && app.schedule().homes.is_some_and(|set| set.contains(&id)));
                            let color = app.scope_tone(id).line;
                            let arrow = if cfg!(target_os = "android") {
                                32.
                            } else {
                                19.
                            };
                            let mut line = row()
                                .h(px(height))
                                .w_full()
                                .gap_0()
                                .pl(px(depths[j].min(5) as f32 * 11.));
                            if branches.contains(&id) {
                                let closed = r.collapsed.contains(&id);
                                line = line.child(
                                    control(("expand-range", j))
                                        .w(px(arrow))
                                        .px_0()
                                        .h(px(height))
                                        .justify_center()
                                        .aria_label(format!(
                                            "{} {}",
                                            if closed { "展开" } else { "折叠" },
                                            s.name
                                        ))
                                        .child(crate::icons::icon_at(
                                            if closed { Icon::Right } else { Icon::Down },
                                            colors().muted,
                                            12.,
                                        ))
                                        .on_click(cx.listener(move |app, _, _, cx| {
                                            app.choose_range(Choice::Expand(id, closed), cx);
                                            cx.stop_propagation()
                                        })),
                                );
                            } else {
                                line = line.child(div().w(px(arrow)).flex_none());
                            }
                            let path = scope_caption(&app.shown, id);
                            let button = control(("pick-range", j))
                                .flex_1()
                                .h(px(height))
                                .min_w_0()
                                .justify_start()
                                .px(px(4.))
                                .gap(px(8.))
                                .aria_selected(checked)
                                .aria_label(path.clone())
                                .child(tick(checked, color))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.))
                                        .text_color(rgb(colors().text))
                                        .child(s.name.clone()),
                                )
                                .tooltip(move |w, cx| {
                                    Tooltip::new(format!("{path} · Alt 点按只看此项")).build(w, cx)
                                })
                                .on_click(cx.listener(
                                    move |app, event: &gpui_kit::ClickEvent, _, cx| {
                                        app.nav.ranges.keys = false;
                                        app.choose_range(
                                            if event.modifiers().alt {
                                                Choice::Only(id)
                                            } else {
                                                Choice::Toggle(id)
                                            },
                                            cx,
                                        );
                                        cx.stop_propagation()
                                    },
                                ));
                            Some(line.child(
                                app.drawer_mark(DrawerTarget::Range(Choice::Only(id)), button),
                            ))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&ranges.scroll)
            .min_h_0()
            .flex_1();
        panel.flex_1().min_h_0().max_h(px(max)).child(tree)
    }
}

fn tick(selected: bool, color: u32) -> Div {
    div()
        .size(px(14.))
        .flex_none()
        .flex()
        .justify_center()
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(color))
        .when(selected, |d| {
            d.bg(rgb(color))
                .child(crate::icons::icon_at(Icon::Check, 0xffffff, 12.))
        })
}
