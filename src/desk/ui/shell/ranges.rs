//! Filtering is a board operation. Only the separate directory command navigates.
use super::*;
use crate::desk::schedule::{Choice, Selection};
use gpui_kit::accesskit::{Role, Toggled};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use std::collections::HashSet;

mod month;

const HEADER: f32 = 34.;
pub(super) const WORK_HEADER: f32 = 37.;
const GAP: f32 = 14.;
const ROW: f32 = if cfg!(target_os = "android") {
    44.
} else {
    29.
};

impl Workbench {
    fn visible_branches(&self) -> Vec<usize> {
        self.nav.ranges.folds.rows(&self.shown.scopes)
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

    pub(super) fn reveal_branch(&self, index: usize) {
        let ranges = &self.nav.ranges;
        // A small drawer can scroll as well as the list inside it. Reveal
        // the list after the optional calendar, heading and optional hint.
        let tree =
            usize::from(ranges.show_month) + 1 + usize::from(ranges.empty() || ranges.waiting());
        ranges.viewport.scroll_to_top_of_item(tree);
        ranges.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
    }

    pub(in crate::desk::ui) fn focus_ranges(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.list_key() != Some(layout::ListKey::Schedule) || !self.shell_ready(cx) {
            return;
        }
        if self.paper_space(self.viewport_width()) < pane::LIST_SPLIT {
            self.show_drawer(true, w, cx);
        } else {
            self.panels.hidden_lists.remove(&layout::ListKey::Schedule);
            self.panels.drawer_target = self.range_rows().first().map(|r| r.0);
            if self.panels.drawer_target.is_some() {
                self.reveal_branch(0);
            }
        }
        self.nav.ranges.keys = true;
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
            Choice::None => r.set(Selection::all(false)),
            Choice::All => r.set(Selection::all(true)),
            Choice::Reset => r.set(Selection::Current),
            Choice::Expand(branch, expand) => {
                let scopes = &desk.scopes;
                if branch.is_some_and(|id| !scopes.iter().any(|s| s.id == id)) {
                    return;
                }
                let focus = match self.panels.drawer_target {
                    Some(DrawerTarget::Range(Choice::Only(id))) => Some(id),
                    _ => None,
                };
                if let Some(anchor) = r.fold(desk, branch, expand, focus) {
                    self.panels.drawer_target = Some(DrawerTarget::Range(Choice::Only(anchor)));
                    if (r.keys || self.panels.drawer)
                        && (branch.is_none() || Some(anchor) != focus)
                        && let Some(index) = r
                            .folds
                            .rows(scopes)
                            .iter()
                            .position(|&i| scopes[i].id == anchor)
                    {
                        self.reveal_branch(index);
                    }
                }
                cx.notify();
                return;
            }
            Choice::Only(id) | Choice::Toggle(id) | Choice::ToggleHome(id) => {
                if !desk.scopes.iter().any(|s| s.id == id) {
                    return;
                }
                match choice {
                    Choice::Only(_) => r.set(Selection::only(id)),
                    Choice::ToggleHome(_) => r.toggle_home(id, desk),
                    _ => r.toggle(id, desk),
                }
            }
        }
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
        cx.notify();
    }

    fn range_actions(&self, cx: &mut Context<Self>) -> Div {
        use gpui_kit::component::{
            Sizable as _,
            button::{Button, ButtonVariants as _},
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        let owner = cx.weak_entity();
        let month = self.nav.ranges.show_month;
        let fold_all = self.nav.ranges.folds.expand_all_action(&self.shown.scopes);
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
                        (Choice::Reset, "还原当前范围"),
                    ] {
                        let view = owner.clone();
                        let item = PopupMenuItem::new(label);
                        menu = menu.item(item.on_click(move |_, _, cx| {
                            let _ = view.update(cx, |app, cx| app.choose_range(choice, cx));
                        }));
                    }
                    let calendar = owner.clone();
                    let view = owner.clone();
                    menu = menu
                        .separator()
                        .item(PopupMenuItem::new("管理目录…").on_click(move |_, w, cx| {
                            let _ = view.update(cx, |app, cx| {
                                app.activate_drawer_target(
                                    DrawerTarget::Link(DrawerLink::Directory),
                                    w,
                                    cx,
                                )
                            });
                        }))
                        .item(PopupMenuItem::new("小月历").checked(month).on_click(
                            move |_, _, cx| {
                                let _ = calendar.update(cx, |app, cx| {
                                    app.nav.ranges.show_month = !month;
                                    cx.notify();
                                });
                            },
                        ));
                    if let Some(expand) = fold_all {
                        let label = if expand {
                            "全部展开"
                        } else {
                            "全部收起"
                        };
                        let view = owner.clone();
                        menu = menu.separator().item(PopupMenuItem::new(label).on_click(
                            move |_, _, cx| {
                                let _ = view.update(cx, |app, cx| {
                                    app.choose_range(Choice::Expand(None, expand), cx)
                                });
                            },
                        ));
                    }
                    menu.separator()
                        .label("勾选包含所有下级")
                        .label("Shift 只切换本级 · Alt 只看本级")
                }),
        )
    }

    pub(super) fn range_filter(&self, cx: &mut Context<Self>) -> Div {
        let ranges = &self.nav.ranges;
        let rows = self.visible_branches();
        let marks = ranges.selection.marks(&self.shown);
        let depths = self.scope_depths();
        let branches = self
            .shown
            .scopes
            .iter()
            .filter_map(|s| s.home)
            .collect::<HashSet<_>>();
        let status = ranges.empty() || ranges.waiting();
        let work = if self.nav.mode == Mode::Items {
            vec![]
        } else {
            self.schedule_indices()
        };
        let actor = cfg!(feature = "team") && self.nav.mode == Mode::Week;
        let heading = !work.is_empty() || actor;
        let weeks = if ranges.show_month {
            month::weeks(self.shown.view.date)
        } else {
            0
        };
        let viewport = ranges.viewport.clone();
        let height = f32::from(viewport.bounds().size.height);
        let room = height
            - HEADER
            - month::height(weeks)
            - if status { HEADER } else { 0. }
            - if heading { WORK_HEADER } else { 0. }
            - if work.is_empty() { 0. } else { GAP };
        let (branches_visible, items_visible) = allocate(room, rows.len(), work.len());
        // The week grid uses the same post-layout measurement. On the first
        // paint and after resizing, the true height is known only in prepaint.
        let probe = gpui_kit::canvas(
            |_, _, _| (),
            move |_, _, w, _| {
                let now = f32::from(viewport.bounds().size.height);
                if now > 0. && now != height {
                    w.request_animation_frame();
                }
            },
        )
        .absolute()
        .size_full();

        let mut panel = pane::scroll("schedule-sidebar")
            .track_scroll(&ranges.viewport)
            .gap_0()
            .when(weeks > 0, |d| d.child(self.mini_month(weeks, cx)))
            .child(
                row()
                    .flex_none()
                    .h(px(HEADER))
                    .justify_between()
                    .child(pane::group("工作范围"))
                    .child(self.range_actions(cx)),
            );
        if status {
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
                    .h(px(HEADER))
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
        let count = rows.len();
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
                            let checked = *marks.get(&id)?;
                            let color = app.scope_tone(id).line;
                            let arrow = if cfg!(target_os = "android") {
                                32.
                            } else {
                                19.
                            };
                            let mut line = row()
                                .h(px(ROW))
                                .w_full()
                                .gap_0()
                                .pl(px(depths[j].min(5) as f32 * 11.));
                            if branches.contains(&id) {
                                let closed = r.folds.closed(id);
                                line = line.child(
                                    control(("expand-range", j))
                                        .w(px(arrow))
                                        .px_0()
                                        .h(px(ROW))
                                        .justify_center()
                                        .aria_expanded(!closed)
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
                                            app.choose_range(Choice::Expand(Some(id), closed), cx);
                                            cx.stop_propagation()
                                        })),
                                );
                            } else {
                                line = line.child(div().w(px(arrow)).flex_none());
                            }
                            let path = scope_caption(&app.shown, id);
                            let action = if !branches.contains(&id) {
                                "Alt 点按只看此项"
                            } else {
                                "勾选联动下级 · Shift 只切换本级 · Alt 只看本级"
                            };
                            let button = control(("pick-range", j))
                                .flex_1()
                                .h(px(ROW))
                                .min_w_0()
                                .justify_start()
                                .pl(px(4.))
                                // Reserve the thumb and a text gap even when the tree fits.
                                .pr(px(16.))
                                .gap(px(8.))
                                .role(Role::CheckBox)
                                .aria_toggled(checked)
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
                                    calendar::hover_note(&format!("{path}\n{action}")).build(w, cx)
                                })
                                .on_click(cx.listener(
                                    move |app, event: &gpui_kit::ClickEvent, _, cx| {
                                        app.nav.ranges.keys = false;
                                        app.choose_range(
                                            if event.modifiers().alt {
                                                Choice::Only(id)
                                            } else if event.modifiers().shift {
                                                Choice::ToggleHome(id)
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
        if branches_visible > 0 {
            panel = panel.child(list_frame(
                branches_visible,
                ROW,
                count,
                &ranges.scroll,
                tree,
            ));
        }
        if heading {
            panel = panel.child(
                self.schedule_list(work, items_visible, cx)
                    .when(items_visible > 0, |list| list.mt(px(GAP))),
            );
        }
        column().relative().flex_1().child(panel).child(probe)
    }
}

fn tick(selected: Toggled, color: u32) -> Div {
    div()
        .size(px(14.))
        .flex_none()
        .flex()
        .justify_center()
        .items_center()
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(color))
        .when(selected == Toggled::True, |d| {
            d.bg(rgb(color))
                .child(crate::icons::icon_at(Icon::Check, 0xffffff, 12.))
        })
        .when(selected == Toggled::Mixed, |d| {
            d.bg(rgb(color))
                .child(div().w(px(8.)).h(px(2.)).rounded(px(1.)).bg(rgb(0xffffff)))
        })
}

pub(super) fn list_frame(
    visible: usize,
    row: f32,
    count: usize,
    scroll: &UniformListScrollHandle,
    list: impl IntoElement,
) -> Div {
    column()
        .relative()
        .flex_none()
        .h(px(visible as f32 * row))
        .child(list)
        .when(count > visible, |d| {
            d.child(
                Scrollbar::vertical(scroll)
                    .mode(ScrollbarMode::Always)
                    .styles(|s| s.thumb(|t| t.width(px(3.)).bg(rgb(colors().edge)))),
            )
        })
}

// Lend unused space to the other list. Round down to whole rows and keep
// one reachable row per non-empty list even in an overflowing drawer.
fn allocate(room: f32, scopes: usize, items: usize) -> (usize, usize) {
    const ITEM: f32 = pane::SUMMARY_HEIGHT;
    let minimum = scopes.min(1) as f32 * ROW + items.min(1) as f32 * ITEM;
    let room = room.max(minimum);
    let reserved = (room * 0.4 / ITEM).round().max(1.).min(items as f32) * ITEM;
    let shown = scopes.min(((room - reserved) / ROW).floor().max(1.) as usize);
    let work = items.min(((room - shown as f32 * ROW) / ITEM).floor() as usize);
    (shown, work)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pane::SUMMARY_HEIGHT as ITEM;

    #[test]
    fn no_empty_slot_and_no_half_row() {
        let room = 15. * ROW + ITEM;
        assert_eq!(allocate(room, 90, 0), ((room / ROW) as usize, 0));
        assert_eq!(allocate(room, 90, 1), (15, 1));
        assert_eq!(allocate(room, 1, 90), (1, ((room - ROW) / ITEM) as usize));
    }

    #[test]
    fn small_windows_preserve_each_nonempty_list_and_never_waste_another_full_row() {
        for height in (-270..=1480).step_by(3) {
            for scopes in [0, 1, 2, 70] {
                for items in [0, 1, 4, 500] {
                    let room = height as f32;
                    let (s, i) = allocate(room, scopes, items);
                    assert!((scopes.min(1)..=scopes).contains(&s));
                    assert!((items.min(1)..=items).contains(&i));
                    let minimum = scopes.min(1) as f32 * ROW + items.min(1) as f32 * ITEM;
                    let used = s as f32 * ROW + i as f32 * ITEM;
                    assert!(used <= room.max(minimum));
                    assert!(s == scopes || room - used < ROW);
                    assert!(i == items || room - used < ITEM);
                }
            }
        }
    }
}
