//! Review the exact payload destinations before handing work to independent
//! processes. Refresh the list without issuing an operation from render.
mod center;
use super::*;
use gpui_kit::component::input::Textarea;
use mcbtodo_client::desk::{BackgroundJob, BackgroundState, RunStatus};
use std::collections::HashMap;

pub(in crate::desk) enum BackgroundAction {
    Start(Observation, Vec<BackgroundJob>),
    Stop(Id, Id),
    Recover(Id, Id, BackgroundState),
}

impl BackgroundAction {
    pub(in crate::desk) fn apply(&self, desk: &mut Desk) -> anyhow::Result<()> {
        match self {
            Self::Start(seen, jobs) => {
                anyhow::ensure!(
                    seen.same_scope(desk) && jobs.iter().all(|j| j.matches_preview(desk)),
                    "工作区已变化，请重新核对"
                );
                desk.start_background(jobs)
            }
            Self::Stop(item, run) => desk.stop_background(*item, *run),
            Self::Recover(item, run, state) => desk.recover_background(*item, *run, *state),
        }
    }
    pub(in crate::desk) fn message(&self) -> String {
        match self {
            Self::Start(_, jobs) => {
                format!("已启动 {} 项后台工作，关闭窗口后继续运行。", jobs.len())
            }
            Self::Stop(..) => "已请求停止，请核对最终状态。".into(),
            Self::Recover(_, _, BackgroundState::ResultSaved) => {
                "已补记原结果，没有再次发送。".into()
            }
            Self::Recover(..) => "已登记中断，未重新发送。".into(),
        }
    }
}

#[derive(Default)]
pub(in crate::desk) struct Background {
    sheet: Option<(Observation, Vec<BackgroundJob>, Entity<TextareaState>)>,
    center: Option<center::Center>,
    locate: Option<(Id, Id)>,
    preparing: bool,
    polling: bool,
    states: HashMap<Id, BackgroundState>,
    untracked: std::collections::HashSet<Id>,
}
impl Background {
    pub(super) fn viewing(&self) -> bool {
        self.center.is_some()
    }
    pub(in crate::desk) fn untracked(&self, run: Id) -> bool {
        self.untracked.contains(&run)
    }
    pub(super) fn reviewing(&self) -> bool {
        self.sheet.is_some()
    }
}

impl Workbench {
    pub(in crate::desk) fn request_background(
        &mut self,
        ids: Vec<Id>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.background.preparing || self.background.reviewing() || !self.can_write() {
            return;
        }
        if ids.is_empty()
            || !ids.iter().all(|id| {
                self.shown
                    .view
                    .rows
                    .iter()
                    .any(|r| r.item.id == *id && team::can_background(r, self))
            })
        {
            self.error = Some("分工、状态或可用程序已变化，请核对所选工作。".into());
            cx.notify();
            return;
        }
        let seen = Observation::capture(&self.shown);
        let desk = self.shown.clone();
        self.background.preparing = true;
        self.error = None;
        cx.spawn_in(w, async move |this, cx| {
            let jobs = cx
                .background_spawn(async move {
                    ids.into_iter()
                        .map(|id| desk.prepare_background(id))
                        .collect::<anyhow::Result<Vec<_>>>()
                })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                app.background.preparing = false;
                if app.page != Page::Board
                    || app.form.is_some()
                    || app.settings.is_some()
                    || app.lost_access()
                    || !app.can_write()
                    || app.offline.is_some()
                    || !seen.same_scope(&app.shown)
                    || jobs.as_ref().is_ok_and(|entries| {
                        entries.iter().any(|job| !job.matches_preview(&app.shown))
                    })
                {
                    app.error = Some("工作区已变化，请核对后重试。".into());
                } else {
                    match jobs {
                        Ok(jobs) => {
                            let prompt = cx.new(|cx| {
                                TextareaState::new(w, cx)
                                    .rows(3)
                                    .placeholder("本次交付要求（可选） · 每项单独发送")
                            });
                            app.agents.jobs.clear();
                            app.background.sheet = Some((seen, jobs, prompt));
                            w.focus(&app.focus, cx);
                        }
                        Err(e) => app.error = Some(format!("{e:#}")),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::desk) fn poll_background(&mut self, cx: &mut Context<Self>) {
        self.sync_center(cx);
        if self.background.polling || self.read_denied || self.offline.is_some() {
            return;
        }
        let desk = self.shown.clone();
        let running: Vec<_> = desk.view.rows.iter().filter_map(|r| {
            let run=r.item.execution.runs.last()?;
            (run.status==RunStatus::Running && run.started_by==desk.user_id()
                && matches!(&run.executor, mcbtodo_client::desk::Performer::Agent(name) if !matches!(name.as_str(),"local"|team::SCHEDULE|team::DEPENDENCIES)))
                .then_some((r.item.id,run.id))
        }).collect();
        if running.is_empty() {
            self.background.states.clear();
            self.background.untracked.clear();
            return;
        }
        self.background.polling = true;
        let seen = Observation::capture(&desk);
        cx.spawn(async move |this, cx| {
            let (states, untracked) = cx
                .background_spawn(async move {
                    let mut states = HashMap::new();
                    let mut untracked = std::collections::HashSet::new();
                    for (item, run) in running {
                        match desk.background_state(item, run) {
                            Ok(Some(status)) => {
                                states.insert(run, status);
                            }
                            Ok(None) => {
                                untracked.insert(run);
                            }
                            Err(_) => {}
                        }
                    }
                    (states, untracked)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.background.polling = false;
                if seen == Observation::capture(&app.shown) && !app.read_denied {
                    app.background.states = states;
                    app.background.untracked = untracked;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::desk) fn background_controls(
        &self,
        item: Id,
        run: Id,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(&state) = self.background.states.get(&run) else {
            return div();
        };
        let (message, action) = match state {
            BackgroundState::Running => ("后台执行中 · 关窗后继续", "停止"),
            BackgroundState::Stopping => return caption("正在停止…"),
            BackgroundState::Finishing => return caption("正在保存结果…"),
            BackgroundState::Interrupted => ("进程中断 · 结果未知", "登记中断"),
            BackgroundState::ResultSaved => ("结果已保存在本机", "补记结果"),
        };
        column().gap_1().child(caption(message)).child(
            button("job-control", action)
                .text_color(rgb(if state == BackgroundState::Running {
                    colors().red
                } else {
                    colors().blue
                }))
                .on_click(cx.listener(move |app, _, w, cx| {
                    let action = if state == BackgroundState::Running {
                        BackgroundAction::Stop(item, run)
                    } else {
                        BackgroundAction::Recover(item, run, state)
                    };
                    app.submit(Source::Background(action), w, cx);
                })),
        )
    }

    pub(super) fn background_sheet(
        &self,
        body: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let (seen, jobs, prompt) = self.background.sheet.as_ref().expect("review");
        let stale = !seen.same_scope(&self.shown)
            || self.offline.is_some()
            || !self.can_write()
            || jobs.iter().any(|job| !job.matches_preview(&self.shown));
        let long = prompt.read(cx).value().len() > 4096;
        let mut list = column()
            .gap_2()
            .id("jobs")
            .overflow_y_scroll()
            .max_h(px((height - 452.).max(120.)));
        let mut personal = false;
        for (index, job) in jobs.iter().enumerate() {
            let Some(r) = self
                .shown
                .view
                .rows
                .iter()
                .find(|r| r.item.id == job.item())
            else {
                continue;
            };
            let program = chat::agent_label(job.agent()).to_owned();
            personal |= job.destination().starts_with("已有设置");
            let block = r
                .item
                .block
                .map(|b| {
                    format!(
                        "{} {}",
                        b.start.with_timezone(&self.shown.zone).format("%m/%d"),
                        agenda::time_label(&self.shown, b)
                    )
                })
                .unwrap_or_else(|| "未排期".into());
            let due = r
                .item
                .due
                .map(|d| format!(" · {d} 截止"))
                .unwrap_or_default();
            let mut card = column()
                .p_3()
                .gap_1()
                .rounded_lg()
                .bg(rgb(colors().bg))
                .flex_none()
                .child(
                    row()
                        .child(
                            div()
                                .text_color(rgb(colors().blue))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(program),
                        )
                        .child(caption(job.destination())),
                )
                .child(div().text_size(px(16.)).child(r.item.title.clone()))
                .child(caption(format!("计划　{block}{due}")));
            if let Some((result, feedback)) = job.returned_result(&self.shown) {
                let selected = job.revising();
                let mut toggle = button(
                    ("retry-source", index),
                    if selected {
                        "已附上 · 移除"
                    } else {
                        "附上原文与意见"
                    },
                );
                if selected {
                    toggle = primary(toggle);
                }
                card = card
                    .child(div().h(px(1.)).my_1().bg(rgb(colors().rule)))
                    .child(
                        row()
                            .justify_between()
                            .child(caption("上次退回 · 仅供本项修订"))
                            .child(toggle.on_click(cx.listener(move |app, _, _, cx| {
                                if let Some((_, jobs, _)) = app.background.sheet.as_mut()
                                    && let Some(job) = jobs.get_mut(index)
                                {
                                    if let Err(e) = job.set_revising(&app.shown, !selected) {
                                        app.error = Some(e.to_string());
                                    }
                                    cx.notify();
                                }
                            }))),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(22.))
                            .child(format!("复核意见　{feedback}")),
                    )
                    .child(caption(result).line_height(px(20.)));
            }
            list = list.child(card);
        }
        let mut buttons = row()
            .justify_end()
            .child(
                button("cancel-launch", "取消").on_click(cx.listener(|app, _, w, cx| {
                    w.focus(&app.focus, cx);
                    app.background.sheet = None;
                    cx.notify();
                })),
            );
        if !stale && !long {
            buttons = buttons.child(
                primary(button(
                    "launch-background",
                    if jobs.len() > 1 {
                        "并行启动"
                    } else {
                        "启动"
                    },
                ))
                .on_click(cx.listener(|app, _, w, cx| {
                    if let Some((seen, mut jobs, prompt)) = app.background.sheet.take() {
                        let text = prompt.read(cx).value();
                        for j in &mut jobs {
                            j.set_instruction(&text);
                            j.set_skills(&app.agents.jobs);
                        }
                        app.agents.jobs.clear();
                        w.focus(&app.focus, cx);
                        app.submit(
                            Source::Background(BackgroundAction::Start(seen, jobs)),
                            w,
                            cx,
                        );
                    }
                })),
            );
        }
        let mut panel = dialog(width).p_5().gap_3().max_h(px(height-20.)).id("agent-review-sheet").overflow_y_scroll()
            .child(title(format!("在后台运行 {} 项工作",jobs.len())))
            .child(caption(format!("{} · {}　每项单独发送标题、计划、截止日和就绪状态。实际执行单独计时。",self.shown.view.date,self.shown.zone)))
            .child(list)
            .child(self.skill_button(true,cx))
            .child(Textarea::new(prompt).aria_label("本次交付要求").w_full().h(px(82.)))
            .child(caption("默认不发聊天、历史结果或复核意见。技能按批次附上，修订材料仅发给对应工作。结果将写入共享工作。关窗后继续运行，时限由程序配置决定。"));
        if long {
            panel = panel.child(
                caption("要求已超过 4096 字节，请缩短后再发送。").text_color(rgb(colors().red)),
            );
        }
        if personal {
            panel = panel.child(
                caption("已有设置可能连接外部服务并产生费用。").text_color(rgb(colors().amber)),
            );
        }
        if stale {
            panel = panel
                .child(caption("工作已变化，请取消后重新核对。").text_color(rgb(colors().red)));
        }
        window_content()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, e: &gpui_kit::KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    w.focus(&app.focus, cx);
                    app.background.sheet = None;
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .child(self.header(width, cx))
            .child(body)
            .child(
                row()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui_kit::rgba(colors().scrim))
                    .justify_center()
                    .child(panel.child(buttons)),
            )
    }

    pub(super) fn activity_strip(&self, width: f32, cx: &mut Context<Self>) -> Option<Div> {
        let rows = &self.shown.view.rows;
        let count = |s| rows.iter().filter(|r| team::has_status(r, s)).count();
        let active = count(RunStatus::Running);
        let review = count(RunStatus::PendingReview);
        if active == 0 && review == 0 {
            return None;
        }
        let mut strip = row().flex_none().h(px(42.)).px_3().gap_2();
        if width > 535. {
            strip = strip.child(caption("当前范围"));
        }
        for (label, filter, n, color) in [
            ("执行中", Filter::Running, active, colors().mint),
            ("待复核", Filter::PendingReview, review, colors().amber),
        ] {
            if n == 0 && self.nav.filter != filter {
                continue;
            }
            let current = self.nav.filter == filter;
            let mut tab = control(label)
                .rounded_full()
                .child(div().size(px(7.)).rounded_full().bg(rgb(color)))
                .child(format!("{label}  {n}"));
            if current {
                tab = tab.bg(rgb(colors().select)).text_color(rgb(colors().blue));
            }
            strip = strip.child(tab.on_click(cx.listener(move |app, _, w, cx| {
                if app.form.is_none() && !app.sending {
                    app.nav.filter = if current { Filter::All } else { filter };
                    app.clear_search(w, cx);
                    app.nav.reset_focus(Arc::make_mut(&mut app.shown));
                    cx.notify();
                }
            })));
        }
        if !self.background.states.is_empty() && width > 475. {
            let local = self
                .background
                .states
                .values()
                .filter(|s| {
                    matches!(
                        s,
                        BackgroundState::Running
                            | BackgroundState::Stopping
                            | BackgroundState::Finishing
                    )
                })
                .count();
            let issues = self.background.states.len() - local;
            let note = if issues > 0 {
                format!("{issues} 项需核对")
            } else {
                format!("本机后台  {local}")
            };
            strip = strip.child(div().flex_1()).child(
                button("ongoing-jobs", note)
                    .text_color(rgb(if issues > 0 {
                        colors().amber
                    } else {
                        colors().blue
                    }))
                    .on_click(cx.listener(|app, _, w, cx| app.open_center(w, cx))),
            );
        }
        Some(strip)
    }
}
