//! A read-only work lookup. Results keep their ID even when titles repeat.
use super::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Entity, Pixels, ScrollHandle};

pub(in crate::markdown) struct Query {
    input: Entity<InputState>,
    rows: Vec<(Id, String)>,
    hits: Vec<usize>,
    selected: usize,
    scroll: ScrollHandle,
    message: Option<String>,
    _read: gpui_kit::Task<()>,
}

const RESULT_LIMIT: usize = 40;

impl Query {
    fn filter(&mut self, cx: &App) {
        let text = self.input.read(cx).value().trim().to_lowercase();
        let number = text.trim_start_matches(['#', '…']);
        let number_only = text.starts_with(['#', '…']);
        let id_chars = number.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-');
        self.hits = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, (id, title))| {
                (number.is_empty()
                    || (!number_only && title.to_lowercase().contains(&text))
                    || (id_chars
                        && (id.to_string().contains(number)
                            || id.simple().to_string().contains(number))))
                .then_some(i)
            })
            .take(RESULT_LIMIT + 1)
            .collect();
        self.selected = 0;
        self.scroll.set_offset(Default::default());
    }

    pub(super) fn current(&self) -> Option<Id> {
        self.hits.get(self.selected).map(|&i| self.rows[i].0)
    }
}

impl WorkspaceApp {
    pub(super) fn search_geometry(&self) -> (Pixels, Pixels) {
        let (x, size) = search_bounds(f32::from(self.viewport.width));
        (px(x), px(size))
    }

    pub(super) fn start_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some()
            || self.reminders.is_some()
            || self.board.panel.is_some()
            || self.search.is_some()
        {
            return;
        }
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("搜索工作项或编号"));
        cx.subscribe_in(&input, w, |app, field, event: &InputEvent, w, cx| {
            let Some(q) = app.search.as_mut().filter(|q| q.input == *field) else {
                return;
            };
            match event {
                InputEvent::Change => {
                    q.filter(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } if !field.read(cx).is_composing() => {
                    if let Some(id) = q.current() {
                        app.finish_search(Some(id), w, cx);
                    }
                }
                _ => {}
            }
        })
        .detach();
        let paths = self.paths.clone();
        let zone = self.workspace_zone;
        let target = input.clone();
        let read = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    daemon_client::work_unit_graph(&paths, zone)
                        .map(|rows| rows.into_iter().map(|r| (r.id, r.title)).collect())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(q) = app.search.as_mut().filter(|q| q.input == target) else {
                    return;
                };
                match result {
                    Ok(rows) => {
                        q.rows = rows;
                        q.message = None;
                        q.filter(cx);
                    }
                    Err(error) => q.message = Some(format!("无法读取工作项 · {error}")),
                }
                cx.notify();
            });
        });
        input.update(cx, |s, cx| s.focus(w, cx));
        self.search = Some(Query {
            input,
            rows: vec![],
            hits: vec![],
            selected: 0,
            scroll: Default::default(),
            message: Some("正在查找…".into()),
            _read: read,
        });
        cx.notify();
    }

    pub(super) fn search_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(q) = &mut self.search
            && !q.hits.is_empty()
            && !q.input.read(cx).is_composing()
        {
            q.selected = q
                .selected
                .saturating_add_signed(delta)
                .min(q.hits.len().min(RESULT_LIMIT) - 1);
            q.scroll.scroll_to_item(q.selected);
            cx.notify();
        }
    }

    pub(super) fn finish_search(&mut self, id: Option<Id>, w: &mut Window, cx: &mut Context<Self>) {
        if self.search.take().is_none() {
            return;
        }
        w.focus(&self.focus_handle, cx);
        if let Some(id) = id {
            self.jump(self.day, Location::Work(Some(id)), cx);
        }
        cx.notify();
    }

    pub(super) fn search_overlay(&self, q: &Query, cx: &mut Context<Self>) -> Div {
        let (x, size) = self.search_geometry();
        let width = size.max(px(420.)).min(self.viewport.width - px(32.));
        let sx = (x + (size - width) / 2.)
            .max(px(12.))
            .min(self.viewport.width - width - px(12.));
        let mut list = column()
            .id("markdown-results")
            .track_scroll(&q.scroll)
            .overflow_y_scroll()
            .max_h(self.viewport.height * 0.7)
            .p(px(7.))
            .gap_0p5();
        if q.hits.is_empty() {
            list = list
                .child(caption(q.message.clone().unwrap_or_else(|| "没有匹配的工作".into())).p_3());
        }
        for (i, &n) in q.hits.iter().take(RESULT_LIMIT).enumerate() {
            let (id, name) = &q.rows[n];
            let id = *id;
            list = list.child(
                control(("match", i))
                    .h(px(37.))
                    .w_full()
                    .when(q.selected == i, |r| r.bg(rgb(colors().select)))
                    .child(icon(Icon::List, colors().muted))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .child(name.clone())
                            .text_size(px(12.))
                            .text_color(rgb(colors().text)),
                    )
                    .child(caption(abbreviated(id)))
                    .on_click(cx.listener(move |a, _, w, cx| a.finish_search(Some(id), w, cx))),
            );
        }
        if q.hits.len() > RESULT_LIMIT {
            list = list.child(
                caption("仅显示前 40 项，继续输入可缩小范围")
                    .p_2()
                    .text_size(px(11.)),
            );
        }
        column()
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .id("dismiss-markdown-lookup")
                    .on_click(cx.listener(|a, _, w, cx| a.finish_search(None, w, cx))),
            )
            .child(
                div()
                    .absolute()
                    .left(x)
                    .top(px(7.))
                    .w(size)
                    .h(px(29.))
                    .occlude()
                    .bg(rgb(colors().panel))
                    .child(
                        Input::new(&q.input)
                            .aria_label("搜索工作项或编号")
                            .w_full()
                            .h(px(29.)),
                    ),
            )
            .child(
                column()
                    .absolute()
                    .left(sx)
                    .top(px(43.))
                    .w(width)
                    .occlude()
                    .bg(rgb(colors().panel))
                    .rounded(px(11.))
                    .border_1()
                    .border_color(rgb(colors().border))
                    .shadow(flyout_shadow())
                    .child(list),
            )
    }
}
