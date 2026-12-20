//! Native, offline Markdown workspace. Only explicit task actions may write.
use super::{Task, View};
use anyhow::Result;
use chrono::{NaiveDate, Utc};
use gpui_kit::{
    AppContext as _, Context, Div, ElementId, Entity, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, PathPromptOptions,
    Render, StatefulInteractiveElement as _, Styled as _, Window, WindowBounds, WindowOptions,
    component::{
        ActiveTheme as _, Disableable as _, IconName, Theme,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    div, open_window, px, size,
};
use std::{cell::Cell, path::PathBuf, rc::Rc};

pub fn run(vault: Option<PathBuf>, date: NaiveDate, timezone: String) -> Result<()> {
    let failure = Rc::new(Cell::new(None));
    let on_error = failure.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            let opening = open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::centered(None, size(px(980.), px(720.)), cx)),
                    window_min_size: Some(size(px(540.), px(400.))),
                    ..Default::default()
                },
                cx,
                move |window, cx| {
                    Theme::sync_system_appearance(Some(window), cx);
                    window
                        .observe_window_appearance(|w, cx| {
                            Theme::sync_system_appearance(Some(w), cx)
                        })
                        .detach();
                    window.set_window_title("mcbtodo · Markdown 工作台");
                    cx.new(|cx| Workspace::new(vault, date, timezone, window, cx))
                },
            );
            cx.spawn(async move |cx| {
                let result = opening.await;
                cx.update(|cx| match result {
                    Ok(_) => cx.activate(true),
                    Err(e) => {
                        on_error.set(Some(e));
                        cx.quit();
                    }
                });
            })
            .detach();
        });
    failure.take().map_or(Ok(()), Err)
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Tasks,
    Report(View),
}

const TABS: [(Page, &str, IconName); 4] = [
    (Page::Tasks, "任务", IconName::CircleCheck),
    (Page::Report(View::Agenda), "日程", IconName::Calendar),
    (Page::Report(View::Outline), "大纲", IconName::BookOpen),
    (Page::Report(View::Doctor), "检查", IconName::Info),
];

enum Content {
    Loading,
    Tasks(Vec<Task>),
    Report(Vec<String>),
    Failed(String),
}

enum Edit {
    Create(String),
    Toggle(Task),
}

struct Workspace {
    vault: Option<PathBuf>,
    date: NaiveDate,
    timezone: String,
    page: Page,
    content: Content,
    read: Option<gpui_kit::Task<()>>,
    writing: bool,
    picking: bool,
    focus: FocusHandle,
    draft: Entity<InputState>,
}

impl Workspace {
    fn new(
        vault: Option<PathBuf>,
        date: NaiveDate,
        timezone: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let draft = cx.new(|cx| InputState::new(window, cx).placeholder("输入新任务，按回车添加"));
        cx.subscribe_in(&draft, window, |app, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                app.create(window, cx);
            }
        })
        .detach();
        let mut app = Self {
            vault,
            date,
            timezone,
            page: Page::Report(View::Agenda),
            content: Content::Loading,
            read: None,
            writing: false,
            picking: false,
            focus,
            draft,
        };
        app.refresh(cx);
        app
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        if self.writing {
            return;
        }
        let (page, date, zone) = (self.page, self.date, self.timezone.clone());
        self.content = Content::Loading;
        // Replacing the foreground task cancels delivery of an older query,
        // even when the previous CLI process is still returning its output.
        self.read = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    match page {
                        Page::Tasks => super::tasks(&vault, &zone).map(Content::Tasks),
                        Page::Report(view) => {
                            super::query(&vault, date, &zone, view).map(Content::Report)
                        }
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.content = result.unwrap_or_else(|e| Content::Failed(format!("{e:#}")));
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.writing || self.picking {
            return;
        }
        self.picking = true;
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("打开 Markdown 工作区".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = dialog.await;
            let _ = this.update_in(cx, |app, w, cx| {
                app.picking = false;
                match result {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        if app.vault.as_ref() != paths.first() {
                            app.draft.update(cx, |s, cx| s.set_value("", w, cx));
                            app.vault = paths.into_iter().next();
                        }
                        app.refresh(cx);
                    }
                    Ok(Ok(_)) => {}
                    _ => {
                        app.read = None;
                        app.content = Content::Failed(
                            "无法打开目录选择器。可以使用 --vault 指定已有的 Markdown 目录。"
                                .into(),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.draft.read(cx).value().trim().to_owned();
        if !title.is_empty() {
            self.edit(Edit::Create(title), window, cx);
        }
    }

    fn edit(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        if self.writing || self.picking || !matches!(self.content, Content::Tasks(_)) {
            return;
        }
        self.writing = true;
        let zone = self.timezone.clone();
        let adding = matches!(edit, Edit::Create(_));
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    match edit {
                        Edit::Create(title) => super::create(&vault, &zone, &title),
                        Edit::Toggle(task) => {
                            super::set_completed(&vault, &zone, &task, !task.completed)
                        }
                    }
                })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                app.writing = false;
                match result {
                    Ok(()) => {
                        if adding {
                            app.draft.update(cx, |s, cx| s.set_value("", w, cx));
                        }
                        app.refresh(cx);
                    }
                    Err(e) => {
                        // An interrupted CLI may have committed. Require a fresh read before
                        // another explicit edit and never replay the previous command.
                        app.content = Content::Failed(format!("请刷新并核对任务后再操作。\n{e:#}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn select(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if !self.writing && !self.picking && self.page != page {
            window.focus(&self.focus, cx);
            self.page = page;
            self.refresh(cx);
        }
    }

    fn move_day(&mut self, delta: i8, cx: &mut Context<Self>) {
        if self.writing || self.picking || self.page != Page::Report(View::Agenda) {
            return;
        }
        let day = match delta {
            -1 => self.date.pred_opt(),
            1 => self.date.succ_opt(),
            _ => self
                .timezone
                .parse::<chrono_tz::Tz>()
                .ok()
                .map(|tz| Utc::now().with_timezone(&tz).date_naive()),
        };
        if let Some(day) = day {
            self.date = day;
            self.refresh(cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.secondary(cx) && key.modifiers.number_of_modifiers() == 1 {
            match key.key.as_str() {
                "o" => self.browse(w, cx),
                "r" => self.refresh(cx),
                "1" | "2" | "3" | "4" => {
                    self.select(TABS[(key.key.as_bytes()[0] - b'1') as usize].0, w, cx)
                }
                "w" | "q" => cx.quit(),
                _ => return,
            }
        } else if !key.modifiers.modified() && self.page == Page::Report(View::Agenda) {
            match key.key.as_str() {
                "left" => self.move_day(-1, cx),
                "right" => self.move_day(1, cx),
                "t" => self.move_day(0, cx),
                _ => return,
            }
        } else {
            return;
        }
        cx.stop_propagation();
    }
}

fn row() -> Div {
    div().flex().items_center().flex_none().gap_2().min_w_0()
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let locked = self.writing || self.picking;
        let modifier = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        };
        let mut header = row()
            .h(px(60.))
            .px_5()
            .border_b_1()
            .border_color(colors.border)
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(19.))
                    .child("mcbtodo"),
            )
            .child(
                div()
                    .pl_2()
                    .flex_1()
                    .truncate()
                    .text_color(colors.muted_foreground)
                    .child(
                        self.vault
                            .as_deref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| "离线工作台".to_owned()),
                    ),
            );
        let mut panel = div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .text_size(px(14.))
            .bg(colors.background)
            .text_color(colors.foreground);
        let browse = Button::new("open")
            .icon(IconName::FolderOpen)
            .disabled(locked)
            .tooltip(format!("打开工作区  {modifier}O"))
            .on_click(cx.listener(|app, _, w, cx| app.browse(w, cx)));
        if self.vault.is_none() {
            let mut welcome = div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .flex_1()
                .gap_4()
                .p_6()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(25.))
                        .child("打开 Markdown 工作区"),
                )
                .child(
                    div()
                        .text_color(colors.muted_foreground)
                        .child("在本机管理任务、查看日程和大纲，无需后台服务。"),
                )
                .child(browse.primary().label("选择文件夹…"));
            if let Content::Failed(error) = &self.content {
                welcome = welcome.child(div().text_color(colors.danger).child(error.clone()));
            }
            return panel.child(header).child(welcome);
        }
        header = header.child(browse.label("切换目录")).child(
            Button::new("refresh")
                .icon(IconName::RefreshCw)
                .ghost()
                .accessibility_label("刷新")
                .tooltip(format!("刷新  {modifier}R"))
                .loading(matches!(self.content, Content::Loading) || self.writing)
                .disabled(locked)
                .on_click(cx.listener(|app, _, _, cx| app.refresh(cx))),
        );
        let mut tabs = row().px_5().py_3();
        for (i, (page, label, icon)) in TABS.into_iter().enumerate() {
            let tab = Button::new(ElementId::named_usize("tab", i))
                .icon(icon)
                .label(label)
                .tooltip(format!("{label}  {modifier}{}", i + 1))
                .disabled(locked)
                .on_click(cx.listener(move |app, _, w, cx| app.select(page, w, cx)));
            tabs = tabs.child(if self.page == page {
                tab.primary()
            } else {
                tab.ghost()
            });
        }
        panel = panel.child(header).child(tabs);
        if self.page == Page::Report(View::Agenda) {
            panel = panel.child(
                row()
                    .px_5()
                    .pb_3()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(20.))
                            .child(self.date.format("%Y 年 %-m 月 %-d 日").to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_color(colors.muted_foreground)
                            .child(self.timezone.clone()),
                    )
                    .child(
                        Button::new("prev")
                            .icon(IconName::ChevronLeft)
                            .accessibility_label("前一天")
                            .tooltip("前一天  ←")
                            .on_click(cx.listener(|app, _, _, cx| app.move_day(-1, cx))),
                    )
                    .child(
                        Button::new("today")
                            .label("今天")
                            .tooltip("今天  T")
                            .on_click(cx.listener(|app, _, _, cx| app.move_day(0, cx))),
                    )
                    .child(
                        Button::new("next")
                            .icon(IconName::ChevronRight)
                            .accessibility_label("后一天")
                            .tooltip("后一天  →")
                            .on_click(cx.listener(|app, _, _, cx| app.move_day(1, cx))),
                    ),
            );
        }
        if self.page == Page::Tasks {
            let disabled = locked || !matches!(self.content, Content::Tasks(_));
            panel = panel.child(
                row()
                    .px_5()
                    .pb_3()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.draft)
                                .aria_label("新任务标题")
                                .disabled(disabled),
                        ),
                    )
                    .child(
                        Button::new("add")
                            .icon(IconName::Plus)
                            .primary()
                            .label("添加")
                            .disabled(disabled)
                            .on_click(cx.listener(|app, _, w, cx| app.create(w, cx))),
                    ),
            );
        }
        let mut list = div()
            .id("content")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_5()
            .pb_4();
        let line = || {
            row()
                .border_b_1()
                .border_color(colors.border)
                .py_3()
                .line_height(px(22.))
        };
        let message =
            |text: &'static str| div().py_6().text_color(colors.muted_foreground).child(text);
        match &self.content {
            Content::Loading => list = list.child(message("正在读取工作区…")),
            Content::Failed(error) => {
                list = list.child(div().py_4().text_color(colors.danger).child(error.clone()))
            }
            Content::Report(rows) if rows.is_empty() => {
                list = list.child(message(if self.page == Page::Report(View::Agenda) {
                    "这一天没有安排。"
                } else {
                    "没有可显示的内容。"
                }));
            }
            Content::Report(rows) => {
                list = list.children(
                    rows.iter()
                        .map(|text| line().child(div().flex_1().min_w_0().child(text.clone()))),
                );
            }
            Content::Tasks(tasks) => {
                if tasks.is_empty() {
                    list = list.child(message("还没有任务。在上方输入标题开始。"));
                }
                for (i, task) in tasks.iter().enumerate() {
                    let item = task.clone();
                    let (icon, action, ink) = if task.completed {
                        (IconName::CircleCheck, "重新打开", colors.muted_foreground)
                    } else {
                        (IconName::Square, "完成", colors.foreground)
                    };
                    list = list.child(
                        line()
                            .child(
                                Button::new(ElementId::named_usize("toggle", i))
                                    .ghost()
                                    .icon(icon)
                                    .accessibility_label(format!("{action} {}", task.title))
                                    .tooltip(action)
                                    .disabled(locked)
                                    .on_click(cx.listener(move |app, _, w, cx| {
                                        app.edit(Edit::Toggle(item.clone()), w, cx)
                                    })),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(ink)
                                    .child(task.title.clone()),
                            ),
                    );
                }
            }
        }
        panel.child(list)
    }
}
