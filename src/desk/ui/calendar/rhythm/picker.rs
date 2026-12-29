//! A transient search field belongs to the open week popover. The selection
//! belongs to the board; a name, search hit or position never identifies it.
use super::*;
use gpui_kit::{
    WeakEntity,
    component::{
        Sizable as _,
        button::{Button, ButtonVariants as _},
        popover::{Popover, PopoverState},
    },
};

struct Choice {
    actor: Actor,
    name: String,
    detail: String,
    active: bool,
}

impl Choice {
    fn matches(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let text = format!("{} {}", self.name, self.detail).to_lowercase();
        query.split_whitespace().all(|part| text.contains(part))
    }
}

struct Picker {
    input: Entity<InputState>,
    owner: WeakEntity<Workbench>,
    popup: WeakEntity<PopoverState>,
    seen: Observation,
    actors: Vec<Actor>,
    scroll: UniformListScrollHandle,
}

impl Picker {
    fn new(
        owner: WeakEntity<Workbench>,
        popup: WeakEntity<PopoverState>,
        seen: Observation,
        actors: Vec<Actor>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("搜索执行者、账号或 Agent"));
        cx.subscribe_in(&input, w, |picker, _, event: &InputEvent, w, cx| {
            match event {
                InputEvent::Change => {
                    picker.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    // Do not silently favor the first of two namesakes.
                    if let [choice] = picker.choices(cx).as_slice() {
                        picker.select(Some(choice.actor.clone()), w, cx);
                    }
                }
                _ => (),
            }
        })
        .detach();
        input.update(cx, |field, cx| field.focus(w, cx));
        Self {
            input,
            owner,
            popup,
            seen,
            actors,
            scroll: Default::default(),
        }
    }

    fn choices(&self, cx: &App) -> Vec<Choice> {
        let Some(owner) = self.owner.upgrade() else {
            return vec![];
        };
        let app = owner.read(cx);
        if self.seen != Observation::capture(&app.shown) || app.lost_access() {
            return vec![];
        }
        let selected = app.week_actor();
        let query = self.input.read(cx).value().trim().to_lowercase();
        self.actors
            .iter()
            .filter_map(|actor| {
                let name = actor.name(app);
                let detail = actor.full_name(app);
                let choice = Choice {
                    name,
                    detail,
                    active: selected.as_ref() == Some(actor),
                    actor: actor.clone(),
                };
                choice.matches(&query).then_some(choice)
            })
            .collect()
    }

    fn select(&self, actor: Option<Actor>, w: &mut Window, cx: &mut Context<Self>) {
        let _ = self.popup.update(cx, |state, cx| state.dismiss(w, cx));
        let _ = self.owner.update(cx, |app, cx| {
            if self.seen == Observation::capture(&app.shown) && !app.lost_access() {
                app.pick_actor(actor, cx);
            }
        });
    }
}

impl Render for Picker {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let choices = self.choices(cx);
        let count = choices.len();
        let width = (f32::from(w.viewport_size().width) - 52.).clamp(175., 360.);
        let max = (f32::from(w.viewport_size().height) - 198.).clamp(46., 322.);
        let mut body = column()
            .w(px(width))
            .gap_1()
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("执行者  {count}")),
                    )
                    .child(
                        control("clear-actor-picker")
                            .text_color(rgb(colors().accent))
                            .child("显示全部")
                            .on_click(cx.listener(|picker, _, w, cx| picker.select(None, w, cx))),
                    ),
            )
            .child(
                Input::new(&self.input)
                    .aria_label("搜索执行者")
                    .w_full()
                    .h(px(32.))
                    .bg(rgb(colors().field)),
            );
        if choices.is_empty() {
            return body.child(caption("没有匹配的执行者").p_2());
        }
        let list = uniform_list(
            "week-performer-options",
            count,
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let choice = choices.get(i)?;
                        let actor = choice.actor.clone();
                        let title = choice.name.clone();
                        let hint = choice.detail.clone();
                        let mut text = column().flex_1().justify_center().child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        );
                        if choice.name != choice.detail {
                            let subtitle = choice
                                .detail
                                .rsplit_once(" · ")
                                .map_or(&choice.detail[..], |(_, id)| id);
                            text = text.child(caption(subtitle).truncate().text_size(px(11.5)));
                        }
                        Some(
                            control(("week-performer", i))
                                .h(px(46.))
                                .w_full()
                                .bg(rgb(if choice.active {
                                    colors().select
                                } else {
                                    colors().bg
                                }))
                                .child(
                                    div()
                                        .size(px(7.))
                                        .rounded_full()
                                        .flex_none()
                                        .bg(rgb(actor.color())),
                                )
                                .child(text)
                                .children(choice.active.then(|| icon(Icon::Check, colors().accent)))
                                .tooltip(move |w, cx| hover_note(&hint).build(w, cx))
                                .on_click(cx.listener(move |picker, _, w, cx| {
                                    picker.select(Some(actor.clone()), w, cx)
                                })),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .w_full()
        .h(px((count as f32 * 46.).min(max)));
        body = body.child(list);
        if count == 1 {
            body = body.child(caption("按回车选择").text_size(px(11.)));
        }
        body
    }
}

impl Workbench {
    pub(super) fn actor_picker(&self, compact: bool, cx: &mut Context<Self>) -> Popover {
        let owner = cx.weak_entity();
        let desk = &self.shown;
        let seen = Observation::capture(desk);
        let selected = self.week_actor();
        let trigger = if compact {
            Button::new("week-executors").xsmall().child(
                caption(if selected.is_some() {
                    "切换"
                } else {
                    "人员"
                })
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(11.))
                .text_color(rgb(colors().accent)),
            )
        } else {
            let label = selected.map_or_else(|| "全部执行者".to_string(), |actor| actor.name(self));
            Button::new("schedule-actor")
                .w_full()
                .compact()
                .px_0()
                .child(
                    row()
                        .flex_1()
                        .min_w_0()
                        .child(icon(Icon::Plan, colors().muted))
                        .child(div().flex_1().min_w_0().truncate().child(label))
                        .child(icon(Icon::Down, colors().muted)),
                )
        }
        .ghost()
        .tab_stop(false)
        .tooltip("搜索或切换执行者");
        let revision = self.nav.ranges.revision;
        let key = format!(
            "week-picker-{compact}-{revision}-{}-{}-{}-{}-{}",
            desk.scope,
            desk.user_id(),
            desk.view.cursor.epoch,
            desk.view.cursor.seq,
            desk.view.date
        );
        Popover::new(key).trigger(trigger).content(move |_, w, cx| {
            let popup = cx.weak_entity();
            // Both openers share one weekly projection. Resolve it only when
            // opening a menu, never rebuild the calendar on sidebar renders.
            w.use_keyed_state(
                (
                    "performer-query",
                    revision.wrapping_mul(2).wrapping_add(compact as usize),
                ),
                cx,
                |w, cx| {
                    let actors = owner.upgrade().map_or_else(Vec::new, |owner| {
                        let app = owner.read(cx);
                        let desk = &app.shown;
                        if seen != Observation::capture(desk) || app.lost_access() {
                            return vec![];
                        }
                        let days = days_from(app.schedule(), monday(desk.view.date));
                        Rhythm::new(app.schedule(), &days, app.week_actor().as_ref())
                            .tracks
                            .into_iter()
                            .map(|track| track.actor)
                            .collect()
                    });
                    Picker::new(owner.clone(), popup, seen.clone(), actors, w, cx)
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_and_identity_fragments_can_be_combined_in_any_order() {
        let choice = Choice {
            name: "账号 · #000002 · 团队成员很长的显示名".into(),
            detail: "账号 · 团队成员很长的显示名 · b1330000-0000-0000-0000-000000000002".into(),
            active: false,
            actor: Actor::default(),
        };
        assert!(choice.matches("显示名 b133"));
        assert!(choice.matches("0002  团队"));
        assert!(!choice.matches("显示名 000001"));
    }
}
