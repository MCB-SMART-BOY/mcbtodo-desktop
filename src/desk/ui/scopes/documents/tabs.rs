//! Navigation only. Resolve each title against the current inventory, and
//! distinguish window-local drafts from revisions in the workspace.
use super::*;
use gpui_kit::prelude::FluentBuilder as _;

use layout::DrawerTarget;

impl Workbench {
    // Derive keyboard targets and painted rows from exactly the same inventory,
    // fold state and display limit. Non-interactive captions count for scrolling.
    fn document_rows(&self) -> Vec<(Option<DrawerTarget>, String)> {
        let Some(env) = self.room.visible_env(&self.shown) else {
            return vec![(None, "正在核对资料…".into())];
        };
        let mut rows = Vec::new();
        let scope = self.shown.scope;
        let shelf = &self.room.library.shelf;
        let mut groups: [Vec<(Id, String)>; 5] = Default::default();
        for &(home, id) in self.room.library.drafts.keys() {
            let name = if home == scope && env.resources.iter().any(|r| r.id == id) {
                label(env, id)
            } else {
                env.scopes
                    .iter()
                    .find(|s| s.id == home)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| "原范围不可用".into())
            };
            rows.push((Some(DrawerTarget::Draft(home, id)), name));
        }
        let descriptions = env
            .relations
            .iter()
            .filter(|r| r.kind == RelationKind::Describes && r.source == scope)
            .map(|r| r.target)
            .collect::<BTreeSet<_>>();
        let home = env
            .resources
            .iter()
            .map(|r| (r.id, r.home))
            .collect::<BTreeMap<_, _>>();
        let mut missing = 0;
        for (id, mut name) in self.resource_titles() {
            if !env.labels.contains_key(&id) {
                missing += 1;
            }
            let group = if shelf.pinned.contains(&id) {
                0
            } else if home.get(&id) != Some(&scope) {
                4
            } else if descriptions.contains(&id) {
                1
            } else if let Some(date) = self.room.library.entry_dates.get(&id) {
                name = format!("{} · {name}", date.format("%m-%d"));
                3
            } else {
                2
            };
            groups[group].push((id, name));
        }

        rows.push((Some(DrawerTarget::Link("open-period")), "周期手账".into()));
        for (group, docs) in ["置顶", "范围说明", "资料", "每日记录", "收录"]
            .into_iter()
            .zip(groups)
        {
            if docs.is_empty() {
                continue;
            }
            rows.push((
                Some(DrawerTarget::Group(group)),
                format!("{group}  {}", docs.len()),
            ));
            if self.room.library.folded.contains(group) {
                continue;
            }
            let more = docs.len() > 40;
            rows.extend(
                docs.into_iter()
                    .take(40)
                    .map(|(id, name)| (Some(DrawerTarget::Resource(id)), name)),
            );
            if more {
                rows.push((None, "前 40 篇 · 目录查看全部".into()));
            }
        }
        if missing > 0 {
            rows.push((None, format!("有 {missing} 篇未载入标题，暂以编号显示。")));
        }
        rows.push((
            Some(DrawerTarget::Link("library-directory")),
            "目录与集合".into(),
        ));
        rows
    }

    pub(in crate::desk::ui) fn document_targets(&self) -> Vec<DrawerTarget> {
        if self.page != Page::Scopes || !self.room.is_journal() {
            return vec![];
        }
        self.document_rows()
            .into_iter()
            .filter_map(|(target, _)| target)
            .collect()
    }

    pub(in crate::desk::ui) fn reveal_document_target(&self, target: DrawerTarget) {
        if let Some(i) = self
            .document_rows()
            .iter()
            .position(|(t, _)| *t == Some(target))
        {
            self.room.library.tree_scroll.scroll_to_item(i);
        }
    }

    pub(in crate::desk::ui) fn activate_document_target(
        &mut self,
        target: DrawerTarget,
        fix: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            DrawerTarget::Draft(home, id) => {
                if self.sending
                    || self.form.is_some()
                    || self.room.editing()
                    || !self.room.library.drafts.contains_key(&(home, id))
                {
                    return;
                }
                if home != self.shown.scope && self.shown.scopes.iter().any(|s| s.id == home) {
                    self.remember();
                    self.room.library.pending_home = Some((home, id));
                    self.choose_scope(home, Page::Scopes, w, cx);
                } else if home == self.shown.scope
                    && self
                        .room
                        .visible_env(&self.shown)
                        .is_some_and(|e| e.resources.iter().any(|r| r.id == id))
                {
                    self.open_resource(id, w, cx);
                    self.revise_document(id, w, cx);
                } else if let Some(editor) = self.room.library.drafts.remove(&(home, id)) {
                    self.open_room_tab(Tab::Journal, w, cx);
                    editor.field.update(cx, |s, cx| s.focus(w, cx));
                    self.room.editor = Some(editor);
                    self.error = Some("原文已不可用，请先复制本窗口中的草稿。".into());
                    cx.notify();
                }
            }
            DrawerTarget::Resource(id) => self.preview_resource(id, fix, w, cx),
            DrawerTarget::Link("open-period") => self.open_room_tab(Tab::Journal, w, cx),
            DrawerTarget::Link("library-directory") => self.manage_scopes(w, cx),
            DrawerTarget::Group(group) => {
                let folded = &mut self.room.library.folded;
                if !folded.remove(group) {
                    folded.insert(group);
                }
                cx.notify();
            }
            _ => {}
        }
    }

    pub(in crate::desk) fn resource_tree(&self, cx: &mut Context<Self>) -> Div {
        let mut tree = column()
            .id("document-tree")
            .flex_1()
            .gap(px(1.))
            .px_1()
            .overflow_y_scroll()
            .track_scroll(&self.room.library.tree_scroll);
        for (index, (target, name)) in self.document_rows().into_iter().enumerate() {
            let Some(target) = target else {
                tree = tree.child(caption(name).flex_none().px_2().text_size(px(11.)));
                continue;
            };
            let button = control(("tree-row", index))
                .flex_none()
                .justify_start()
                .h(px(29.))
                .px_1();
            let button = match target {
                DrawerTarget::Draft(_, _) => button
                    .child(caption("草稿").text_color(rgb(colors().amber)))
                    .child(div().flex_1().truncate().child(name)),
                DrawerTarget::Resource(id) => {
                    let active = self.room.document == Some(id);
                    let dirty = self
                        .room
                        .library
                        .drafts
                        .contains_key(&(self.shown.scope, id));
                    button
                        .gap_1()
                        .pl_3()
                        .when(active, |b| b.bg(rgb(colors().select)))
                        .child(icon(
                            Icon::Book,
                            if active {
                                colors().accent
                            } else {
                                colors().muted
                            },
                        ))
                        .child(div().flex_1().min_w_0().truncate().child(name))
                        .child(
                            caption(if dirty { "●" } else { "" }).text_color(rgb(colors().amber)),
                        )
                }
                DrawerTarget::Group(group) => button
                    .child(icon(
                        if self.room.library.folded.contains(group) {
                            Icon::Right
                        } else {
                            Icon::Down
                        },
                        colors().muted,
                    ))
                    .child(caption(name).text_size(px(12.))),
                DrawerTarget::Link("open-period") => button
                    .child(icon(Icon::Calendar, colors().muted))
                    .child(name),
                _ => button.child(icon(Icon::Folder, colors().muted)).child(name),
            };
            tree = tree.child(self.drawer_mark(target, button).on_click(cx.listener(
                move |app, e: &gpui_kit::ClickEvent, w, cx| {
                    app.activate_document_target(target, e.click_count() >= 2, w, cx);
                },
            )));
        }
        column().flex_1().child(tree)
    }

    pub(in crate::desk::ui::scopes) fn document_tabs(
        &self,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        use crate::icons::icon_at;
        let lib = &self.room.library;
        let underline = || {
            div()
                .absolute()
                .bottom_0()
                .left(px(10.))
                .right(px(10.))
                .h(px(2.))
                .bg(rgb(colors().ink))
        };
        let mut strip = row()
            .id("document-tabs")
            .flex_1()
            .min_w_0()
            .gap_0()
            .overflow_x_scroll()
            .track_scroll(&lib.strip)
            .child(
                control("period-tab")
                    .rounded_none()
                    .relative()
                    .h(px(TAB_HEIGHT - 1.))
                    .px(px(12.))
                    .text_size(px(12.))
                    .text_color(rgb(colors().subtle))
                    .when(self.room.document.is_none(), |v| {
                        v.text_color(rgb(colors().text))
                            .font_weight(FontWeight::MEDIUM)
                            .child(underline())
                    })
                    .child(icon_at(Icon::Book, colors().muted, 14.))
                    .child("手账")
                    .on_click(cx.listener(|a, _, w, cx| a.open_room_tab(Tab::Journal, w, cx))),
            );
        if let Some(env) = self.room.visible_env(&self.shown) {
            for &id in &lib.shelf.tabs {
                let dirty = lib.drafts.contains_key(&(self.shown.scope, id))
                    || self.room.editor.as_ref().is_some_and(|e| {
                        matches!(e.op,Operation::Revise(doc) if doc==id) && e.dirty(cx)
                    });
                let selected = self.room.document == Some(id);
                let preview = lib.shelf.preview == Some(id);
                let caption = env
                    .labels
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| format!("资料 · {}", short(id)));
                let name = control(format!("select-tab-{id}"))
                    .flex_shrink(1.)
                    .min_w_0()
                    .pl(px(12.))
                    .pr_0()
                    .rounded_none()
                    .h(px(TAB_HEIGHT - 1.))
                    .gap(px(7.))
                    .text_size(px(12.))
                    .child(icon_at(Icon::Book, colors().muted, 14.))
                    .text_color(rgb(if selected {
                        colors().text
                    } else if preview {
                        colors().muted
                    } else {
                        colors().subtle
                    }))
                    .when(selected, |n| n.font_weight(FontWeight::MEDIUM))
                    .child(
                        div()
                            .min_w_0()
                            .flex_shrink(1.)
                            .truncate()
                            .child(caption.clone()),
                    )
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(if preview {
                            format!("{caption}　·　临时预览，双击固定")
                        } else {
                            caption.clone()
                        })
                        .build(w, cx)
                    })
                    .on_click(cx.listener(move |a, e: &gpui_kit::ClickEvent, w, cx| {
                        a.preview_resource(id, e.click_count() > 1, w, cx);
                    }));
                let close = control(format!("close-tab-{id}"))
                    .w(px(23.))
                    .h(px(26.))
                    .px_0()
                    .aria_label("关闭标签")
                    .on_click(cx.listener(move |a, _, w, cx| a.close_document(id, w, cx)));
                let close = if dirty {
                    close.child(div().text_color(rgb(colors().amber)).child("●"))
                } else {
                    close.child(icon_at(Icon::Close, colors().muted, 12.))
                };
                strip = strip.child(
                    row()
                        .id(format!("tab-{id}"))
                        .flex_none()
                        .group("resource-tab")
                        .relative()
                        .max_w(px(if width < 760. { 146. } else { 188. }))
                        .h(px(TAB_HEIGHT - 1.))
                        .gap(px(7.))
                        .pr(px(7.))
                        .hover(|s| s.bg(rgb(colors().soft)))
                        .when(selected, |t| t.child(underline()))
                        .on_mouse_down(
                            gpui_kit::MouseButton::Middle,
                            cx.listener(move |a, _, w, cx| a.close_document(id, w, cx)),
                        )
                        .child(name)
                        .child(close.when(!dirty && !selected, |v| {
                            v.invisible().group_hover("resource-tab", |s| s.visible())
                        })),
                );
            }
        }
        let mut bar = row()
            .flex_none()
            .gap(px(3.))
            .text_size(px(12.))
            .h(px(TAB_HEIGHT))
            .bg(rgb(colors().panel))
            .border_b_1()
            .border_color(rgb(colors().border))
            .pl(px(4.))
            .pr(px(11.))
            .child(strip);
        if !self.room.editing() && self.form.is_none() {
            if width > 520. {
                bar = bar.child(
                    control("documents-home")
                        .child("目录")
                        .on_click(cx.listener(|a, _, w, cx| a.manage_scopes(w, cx))),
                );
            }
            if self
                .room
                .visible_env(&self.shown)
                .is_some_and(|e| e.editable)
            {
                bar = bar.child(
                    control("new-document")
                        .aria_label("新建资料")
                        .px_1()
                        .child(icon(Icon::Plus, colors().muted))
                        .on_click(cx.listener(|a, _, w, cx| a.new_document(None, w, cx))),
                );
            }
            if self.panels.journal_work.is_none() {
                bar = bar.child(
                    control("document-pane")
                        .aria_label("资料与大纲 · F4")
                        .px_1()
                        .child(icon(Icon::Pane, colors().muted))
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.toggle_resource_details(cx);
                        })),
                );
            }
        }
        bar
    }
}
