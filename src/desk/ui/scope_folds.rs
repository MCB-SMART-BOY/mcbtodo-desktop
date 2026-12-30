//! Disclosure is independent of navigation, pending picker selection and
//! the board's work filter. Only an actual scope change reveals both paths.
use super::*;
use gpui_kit::prelude::FluentBuilder as _;
use layout::DrawerTarget;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Tree {
    Directory,
    Picker,
}

pub(super) struct Branches {
    tree: Tree,
    depths: Vec<usize>,
    parents: HashSet<Id>,
    hidden_current: Option<Id>,
}

impl Tree {
    fn folds(self, app: &Workbench) -> &scope_tree::Folds {
        match self {
            Self::Directory => &app.panels.directory_folds,
            Self::Picker => &app.panels.picker_folds,
        }
    }

    pub(super) fn branches(self, app: &Workbench, searching: bool) -> Branches {
        let desk = &app.shown;
        if searching {
            return Branches {
                tree: self,
                depths: Vec::new(),
                parents: HashSet::new(),
                hidden_current: None,
            };
        }
        let anchor = self.folds(app).anchor(&desk.scopes, desk.scope);
        Branches {
            tree: self,
            depths: app.scope_depths(),
            parents: desk.scopes.iter().filter_map(|s| s.home).collect(),
            hidden_current: (anchor != desk.scope).then_some(anchor),
        }
    }

    pub(super) fn actions(self, app: &Workbench, cx: &mut Context<Workbench>) -> Option<Div> {
        let expand = self.folds(app).expand_all_action(&app.shown.scopes)?;
        let label = if expand {
            "全部展开"
        } else {
            "全部收起"
        };
        let key = match self {
            Self::Directory => "directory-fold-all",
            Self::Picker => "picker-fold-all",
        };
        Some(
            div().flex_none().child(
                control(key)
                    .text_size(px(12.))
                    .aria_label(format!("{label}工作范围"))
                    .child(label)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        cx.stop_propagation();
                        self.set(app, None, expand, cx);
                    })),
            ),
        )
    }

    pub(super) fn key(
        self,
        app: &mut Workbench,
        focus: Id,
        key: &str,
        cx: &mut Context<Workbench>,
    ) {
        let expand = key == "right";
        if let Some(id) = self
            .folds(app)
            .branch_for_key(&app.shown.scopes, focus, expand)
        {
            self.set(app, Some(id), expand, cx);
        }
    }

    fn set(
        self,
        app: &mut Workbench,
        branch: Option<Id>,
        expand: bool,
        cx: &mut Context<Workbench>,
    ) {
        let scopes = &app.shown.scopes;
        match self {
            Self::Picker => {
                let folds = &mut app.panels.picker_folds;
                folds.set(scopes, branch, expand);
                app.picker_scope = folds.anchor(scopes, app.picker_scope);
                // Toggling a distant branch must not scroll back to the cursor.
                if branch.is_none() {
                    app.move_scope(0, cx);
                }
            }
            Self::Directory => {
                let folds = &mut app.panels.directory_folds;
                folds.set(scopes, branch, expand);
                let mut focus = folds.anchor(scopes, app.shown.scope);
                if app.panels.drawer
                    && let Some(DrawerTarget::Scope(id)) = app.panels.drawer_target
                {
                    focus = folds.anchor(scopes, id);
                    app.panels.drawer_target = Some(DrawerTarget::Scope(focus));
                }
                app.scroll_directory(branch.unwrap_or(focus));
            }
        }
        cx.notify();
    }
}

impl Branches {
    pub(super) fn line(
        &self,
        app: &Workbench,
        index: usize,
        mut entry: Stateful<Div>,
        count: Option<scope_tree::Count>,
        cx: &mut Context<Workbench>,
    ) -> Div {
        let scope = &app.shown.scopes[index];
        let id = scope.id;
        let tree = self.tree;
        let picker = tree == Tree::Picker;
        let depth = self.depths.get(index).copied().unwrap_or(0).min(5);
        let indent = depth as f32 * if picker { 14. } else { 10. };
        let width = if cfg!(target_os = "android") {
            32.
        } else {
            21.
        };
        let mut line = row()
            .gap_0()
            .w_full()
            .h(px(if picker { 46. } else { pane::ROW_HEIGHT }))
            .when(picker, |line| line.px(px(9.)))
            .pl(px(indent + if picker { 9. } else { 0. }));
        if self.parents.contains(&id) {
            let closed = tree.folds(app).closed(id);
            let action = if closed { "展开" } else { "收起" };
            let arrow = if closed { Icon::Right } else { Icon::Down };
            let key = if picker {
                "picker-branch"
            } else {
                "directory-branch"
            };
            line = line.child(
                control((key, index))
                    .aria_label(format!("{action} {}", scope.name))
                    .aria_expanded(!closed)
                    .px_0()
                    .w(px(width))
                    .h(px(pane::ROW_HEIGHT))
                    .child(icons::icon_at(arrow, colors().muted, 13.))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        cx.stop_propagation();
                        tree.set(app, Some(id), closed, cx);
                    })),
            );
        } else if !self.parents.is_empty() {
            line = line.child(div().w(px(width)).flex_none());
        }
        let contains = self.hidden_current == Some(id);
        if contains {
            entry = entry.child(
                caption("含当前")
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(rgb(colors().accent)),
            );
        }
        let host = cx.weak_entity();
        line.child(
            entry
                .flex_1()
                .pl(px(if self.parents.is_empty() { 9. } else { 3. }))
                .gap(px(7.))
                .tooltip(move |w, cx| {
                    let path = host
                        .read_with(cx, |app, _| {
                            let desk = &app.shown;
                            let mut path = scope_caption(desk, id);
                            if contains {
                                path.push_str(&format!(
                                    "\n当前范围 · {}",
                                    scope_caption(desk, desk.scope)
                                ));
                            }
                            if let Some(n) = count {
                                path.push_str(&format!(
                                    "\n本级 {} 项（含收录） · 含下级归属共 {} 项（已去重）",
                                    n.local, n.total
                                ));
                            }
                            path
                        })
                        .unwrap_or_default();
                    calendar::hover_note(&path).build(w, cx)
                }),
        )
    }
}

impl Workbench {
    pub(super) fn scroll_directory(&self, id: Id) {
        let scopes = &self.shown.scopes;
        if let Some(row) = self
            .panels
            .directory_folds
            .rows(scopes)
            .iter()
            .position(|&i| scopes[i].id == id)
        {
            self.panels
                .tree
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn reveal_scope(&mut self) {
        let desk = &self.shown;
        self.panels.directory_folds.reveal(&desk.scopes, desk.scope);
        self.panels.picker_folds.reveal(&desk.scopes, desk.scope);
        self.scroll_directory(desk.scope);
    }

    pub(super) fn sync_scope_folds(&mut self) {
        if let Some(previous) = &self.panels.scope_seen {
            if previous.same_scope(&self.shown) {
                return;
            }
            if !previous.same_identity(&self.shown) {
                self.panels.directory_folds = Default::default();
                self.panels.picker_folds = Default::default();
            }
        }
        self.panels.scope_seen = Some(Observation::capture(&self.shown));
        self.reveal_scope();
    }
}
