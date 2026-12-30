//! A private projection of the exact inventory shown when the picker opened.
//! A fold only changes row visibility. Only an explicit action previews an edit.
use super::*;
use gpui_kit::component::scroll::Scrollbar;
use std::collections::HashSet;

pub(in crate::desk::ui::scopes) struct PickerState {
    seen: Observation,
    target: Option<Id>,
    pub(in crate::desk::ui::scopes) search: Entity<InputState>,
    rows: Vec<Choice>,
    folded: HashSet<Id>,
    scroll: UniformListScrollHandle,
}

struct Choice {
    id: Id,
    depth: usize,
    origin: String,
    text: String,
    query: String,
    selectable: bool,
    repeated: bool,
}

impl Choice {
    fn new(id: Id, depth: usize, origin: String, text: String, selectable: bool) -> Self {
        let query = format!("{} {origin} {id}", crate::reading::plain(&text)).to_lowercase();
        Self {
            id,
            depth,
            origin,
            text,
            query,
            selectable,
            repeated: false,
        }
    }
}

// The directory comes in preorder. Keep non-selectable scopes as branch
// headings when an eligible object below them would otherwise lose its path.
fn choices(env: &Environment, scope: Id, target: Option<Id>) -> Vec<Choice> {
    let mut contents: HashMap<Id, Vec<_>> = HashMap::new();
    let members: HashSet<_> = env
        .members
        .iter()
        .filter(|m| m.scope == scope)
        .map(|m| m.item)
        .collect();
    if target.is_none() {
        for item in &env.items {
            if !members.contains(&item.id) {
                contents
                    .entry(item.home)
                    .or_default()
                    .push((item.id, "工作", item.title.clone()));
            }
        }
        for doc in &env.resources {
            if !members.contains(&doc.id) {
                let kind = revision_label(&doc.media);
                let name = env
                    .labels
                    .get(&doc.id)
                    .cloned()
                    .unwrap_or_else(|| format!("{kind}  ·  {}", short(doc.id)));
                contents
                    .entry(doc.home)
                    .or_default()
                    .push((doc.id, kind, name));
            }
        }
    }
    let mut rows = Vec::new();
    let mut paths: HashMap<Id, (usize, String)> = HashMap::new();
    // An object can never be moved into its own subtree. Collection
    // membership, on the other hand, is independent of ownership.
    for index in scope_tree::visible(&env.scopes, &target.into_iter().collect()) {
        let s = &env.scopes[index];
        if target == Some(s.id) {
            continue;
        }
        let (depth, path) = s.home.and_then(|p| paths.get(&p)).map_or_else(
            || (0, s.name.clone()),
            |(d, path)| (d + 1, format!("{path} / {}", s.name)),
        );
        let selectable = if target.is_some() {
            s.id != scope
        } else {
            !members.contains(&s.id)
        };
        rows.push(Choice::new(
            s.id,
            depth,
            format!("范围 · {path}"),
            s.name.clone(),
            selectable,
        ));
        for (id, kind, name) in contents.remove(&s.id).unwrap_or_default() {
            rows.push(Choice::new(
                id,
                depth + 1,
                format!("{kind} · {path}"),
                name,
                true,
            ));
        }
        paths.insert(s.id, (depth, path));
    }
    let mut last = None;
    rows.reverse();
    rows.retain(|r| {
        if r.selectable || last.is_some_and(|d| d > r.depth) {
            last = Some(r.depth);
            true
        } else {
            false
        }
    });
    rows.reverse();
    let repeated = picker_namesakes(
        rows.iter()
            .filter(|r| r.selectable)
            .map(|r| (r.id, r.origin.as_str(), r.text.as_str())),
    );
    for r in &mut rows {
        r.repeated = repeated.contains(&r.id);
    }
    rows
}

fn visible(rows: &[Choice], folded: &HashSet<Id>, query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let mut skip = None;
    rows.iter()
        .enumerate()
        .filter_map(|(i, r)| {
            if !query.is_empty() {
                return (r.selectable && r.query.contains(&query)).then_some(i);
            }
            if skip.is_some_and(|d| r.depth > d) {
                return None;
            }
            skip = folded.contains(&r.id).then_some(r.depth);
            Some(i)
        })
        .collect()
}

impl Workbench {
    pub(super) fn open_object_picker(
        &mut self,
        target: Option<Id>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(env) = self.room.visible_env(&self.shown).filter(|e| e.editable) else {
            return;
        };
        let scope = self.shown.scope;
        if let Some(id) = target
            && !env
                .scopes
                .iter()
                .any(|s| s.id == id && s.home == Some(scope))
            && !env.items.iter().any(|i| i.id == id && i.home == scope)
            && !env.resources.iter().any(|d| d.id == id && d.home == scope)
        {
            self.notice = Some("对象归属已变，请重新选择。".into());
            cx.notify();
            return;
        }
        let rows = choices(env, scope, target);
        let search = cx.new(|cx| InputState::new(w, cx).placeholder("搜索名称、路径或编号"));
        cx.subscribe(&search, |app, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(picker) = &app.room.picker
                && picker.search == field
            {
                picker.scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            }
        })
        .detach();
        self.room.directory_menu = None;
        self.room.picker = Some(PickerState {
            seen: Observation::capture(&self.shown),
            target,
            search,
            rows,
            folded: HashSet::new(),
            scroll: Default::default(),
        });
        cx.notify();
    }

    pub(super) fn object_picker(
        &self,
        env: &Environment,
        picker: &PickerState,
        cx: &mut Context<Self>,
    ) -> Div {
        let close = control("close-picker")
            .child("取消")
            .on_click(cx.listener(|app, _, w, cx| {
                app.room.picker = None;
                w.focus(&app.focus, cx);
                cx.notify();
            }));
        if !picker.seen.is_current(&self.shown) || !env.editable {
            return row()
                .child(caption("范围或对象已变化，请重新选择。"))
                .child(close);
        }
        let heading = if let Some(id) = picker.target {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(20.))
                .child(crate::reading::decorated(
                    "将「",
                    &label(env, id),
                    "」移入…",
                ))
        } else {
            title("收录已有对象")
        };
        let mut body = column().flex_1().min_h_0().gap_2().p_4().child(
            row()
                .flex_none()
                .child(heading.flex_1().min_w_0().truncate())
                .child(close),
        );
        if picker.rows.is_empty() {
            return body.child(caption(if picker.target.is_some() {
                "没有其他可移入的范围。"
            } else {
                "没有可收录的对象。"
            }));
        }
        let query = picker.search.read(cx).value();
        let searching = !query.trim().is_empty();
        let indices = visible(&picker.rows, &picker.folded, &query);
        body = body.child(
            div()
                .flex_none()
                .child(
                    Input::new(&picker.search)
                        .aria_label("筛选候选对象")
                        .w_full(),
                )
                .on_key_down(|_, _, cx| cx.stop_propagation())
                .on_action(|_: &ScopePrev, _, cx| cx.stop_propagation())
                .on_action(|_: &ScopeNext, _, cx| cx.stop_propagation()),
        );
        if indices.is_empty() {
            return body.child(caption("没有匹配的对象。"));
        }
        let list = uniform_list(
            "object-picker",
            indices.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let picker = app.room.picker.as_ref()?;
                        let index = *indices.get(i)?;
                        let r = picker.rows.get(index)?;
                        Some(app.object_choice(picker, index, r, searching, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&picker.scroll)
        .size_full();
        body.child(
            column()
                .relative()
                .flex_1()
                .child(list)
                .child(Scrollbar::vertical(&picker.scroll)),
        )
    }

    fn object_choice(
        &self,
        picker: &PickerState,
        index: usize,
        r: &Choice,
        searching: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = r.id;
        let mut line = row()
            .w_full()
            .h(px(48.))
            .pr(px(10.))
            .gap_1()
            .border_b_1()
            .border_color(rgb(colors().rule));
        if !searching {
            line = line.pl(px(r.depth.min(5) as f32 * 11.));
            let width = if cfg!(target_os = "android") {
                32.
            } else {
                22.
            };
            if picker
                .rows
                .get(index + 1)
                .is_some_and(|n| n.depth > r.depth)
            {
                let closed = picker.folded.contains(&id);
                line = line.child(
                    control(("object-fold", index))
                        .px_0()
                        .w(px(width))
                        .h(px(pane::ROW_HEIGHT))
                        .aria_label(format!(
                            "{} {}",
                            if closed { "展开" } else { "收起" },
                            r.text
                        ))
                        .aria_expanded(!closed)
                        .child(icons::icon_at(
                            if closed { Icon::Right } else { Icon::Down },
                            colors().muted,
                            13.,
                        ))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(picker) = &mut app.room.picker {
                                if !picker.folded.remove(&id) {
                                    picker.folded.insert(id);
                                }
                                cx.notify();
                            }
                        })),
                );
            } else {
                line = line.child(div().w(px(width)).flex_none());
            }
        }
        let hint = format!("{}\n{}\n{}", r.text, r.origin, id);
        line = line.child(
            column()
                .id(("object-choice", index))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(14.))
                        .child(crate::reading::inline(&r.text)),
                )
                .child(caption(r.origin.clone()).truncate())
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                }),
        );
        if r.selectable {
            if r.repeated {
                line = line.child(caption(format!("#{}", short(id))).flex_none());
            }
            let (name, action) = if let Some(item) = picker.target {
                ("移入", ResourceEdit::Move { id: item, home: id })
            } else {
                (
                    "收录",
                    ResourceEdit::Collect {
                        scope: self.shown.scope,
                        item: id,
                    },
                )
            };
            line = line.child(
                self.action(format!("pick-{id}"), name, action, cx)
                    .aria_label(format!("{name} {} · {}", r.text, r.origin))
                    .h(px(pane::ROW_HEIGHT))
                    .text_color(rgb(colors().accent)),
            );
        }

        line
    }
}

#[cfg(test)]
mod tests;
