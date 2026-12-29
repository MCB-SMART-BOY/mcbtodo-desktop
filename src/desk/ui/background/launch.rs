//! Review the exact payload destinations before handing work to independent
//! processes. Refresh the list without issuing an operation from render.
use super::*;
use gpui_kit::component::input::Textarea;

// This applies to the trimmed instruction, independently of the worker's
// limit on the whole serialized result.
const INSTRUCTION_LIMIT: usize = 4096;

pub(in crate::desk) enum BackgroundAction {
    // The last field is local-only. On a rejected queued launch we can
    // return the exact input without replaying jobs, skills or approvals.
    Start(Observation, Vec<BackgroundJob>, String),
    Stop(Observation, Id, Id),
    Recover(Observation, Id, Id, BackgroundState),
}

impl BackgroundAction {
    pub(in crate::desk) fn is_stop(&self) -> bool {
        matches!(self, Self::Stop(..))
    }

    pub(in crate::desk) fn apply(&self, desk: &mut Desk) -> anyhow::Result<()> {
        match self {
            Self::Start(seen, jobs, _) => {
                anyhow::ensure!(
                    !jobs.is_empty()
                        && seen.same_scope(desk)
                        && jobs.iter().all(|j| j.matches_preview(desk)),
                    "工作区已变化，请重新核对"
                );
                desk.start_background(jobs)
            }
            Self::Stop(seen, item, run) | Self::Recover(seen, item, run, _) => {
                desk.refresh()?;
                // Recover is a user decision about shared data. Invalidate it
                // on every new shared observation, including a change between
                // the final click and this refresh. Stop is just a request.
                if !self.is_stop() {
                    anyhow::ensure!(
                        *seen == Observation::capture(desk),
                        "工作台已更新，未提交。请重新核对执行和本机记录。"
                    );
                }
                anyhow::ensure!(
                    seen.same_scope(desk)
                        && desk.can_write_work()
                        && desk.write_status() == WriteStatus::Ready,
                    "当前账号、范围或写入状态已改变，请先核对。"
                );
                let expected = if let Self::Recover(_, _, _, state) = self {
                    *state
                } else {
                    BackgroundState::Running
                };
                anyhow::ensure!(
                    desk.background_state(*item, *run)? == Some(expected),
                    "本机状态已变化，请重新核对。"
                );
                if self.is_stop() {
                    desk.stop_background(*item, *run)
                } else {
                    desk.recover_background(*item, *run, expected)
                }
            }
        }
    }
    pub(in crate::desk) fn message(&self) -> String {
        match self {
            Self::Start(_, jobs, _) => {
                format!(
                    "已启动 {} 项后台进程，请在任务中心核对每项进度。",
                    jobs.len()
                )
            }
            Self::Stop(..) => "已请求停止，请核对最终状态。".into(),
            Self::Recover(_, _, _, BackgroundState::ResultSaved) => {
                "已按本机暂存补记，请核对共享记录。未重新派发。".into()
            }
            Self::Recover(..) => "已登记中断，未重新发送。".into(),
        }
    }
}

impl Workbench {
    pub(in crate::desk) fn restore_unlaunched(
        &mut self,
        seen: Observation,
        text: String,
        current: &Desk,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty()
            || !seen.same_scope(current)
            || self.lost_access()
            || self.background.sheet.is_some()
        {
            return;
        }
        let input = cx.new(|cx| TextareaState::new(w, cx).rows(3));
        input.update(cx, |s, cx| s.set_value(text, w, cx));
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        // An empty list is a copy-only, non-dispatchable recovery view.
        self.background.sheet = Some(LaunchSheet {
            seen,
            jobs: Vec::new(),
            prompt: input,
            discarding: false,
        });
        w.focus(&self.focus, cx);
    }

    pub(in crate::desk) fn request_background(
        &mut self,
        ids: Vec<Id>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = self.shown.verify_background_login() {
            self.error = Some(e.to_string());
            cx.notify();
            return;
        }
        if self.team_panel.editing() {
            self.error = Some("请先保存或取消当前执行编辑。".into());
            cx.notify();
            return;
        }
        if self.background.preparing.is_some() || self.background.reviewing() || !self.can_write() {
            return;
        }
        if !(1..=8).contains(&ids.len()) {
            self.error = Some("一次可启动 1 至 8 项后台工作，请调整选择。".into());
            cx.notify();
            return;
        }
        if !ids.iter().all(|id| {
            self.shown
                .view
                .rows
                .iter()
                .any(|r| r.item.id == *id && team::can_background(r, self))
        }) {
            self.error = Some("分工、状态或可用程序已变化，请核对所选工作。".into());
            cx.notify();
            return;
        }
        let seen = Observation::capture(&self.shown);
        let origin = self.page;
        let desk_focus = self.shown.focus;
        let chat = self.shown.conversation_id();
        let desk = self.shown.clone();
        let ticket = Id::new_v4();
        self.background.preparing = Some(ticket);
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
                if app.background.preparing != Some(ticket) {
                    return;
                }
                app.background.preparing = None;
                if app.page != origin
                    || !matches!(origin, Page::Board | Page::Chat)
                    || (origin == Page::Chat
                        && (chat != app.shown.conversation_id() || app.shown.focus != desk_focus))
                    || app.model_picker.is_some()
                    || app.lookup.is_some()
                    || app.palette.is_some()
                    || app.activity_focus.is_some()
                    || app.form.is_some()
                    || app.settings.is_some()
                    || app.team_panel.editing()
                    || app.background.viewing()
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
                            cx.observe(&prompt, |_, _, cx| cx.notify()).detach();
                            app.agents.jobs.clear();
                            app.background.sheet = Some(LaunchSheet {
                                seen,
                                jobs,
                                prompt,
                                discarding: false,
                            });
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

    fn launch_stale(&self, seen: &Observation, jobs: &[BackgroundJob]) -> bool {
        jobs.is_empty()
            || self.team_panel.editing()
            || !seen.same_scope(&self.shown)
            || self.offline.is_some()
            || !self.can_write()
            || jobs.iter().any(|job| !job.matches_preview(&self.shown))
    }

    fn cancel_launch(&mut self, discard: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.background.sheet.as_mut() else {
            return;
        };
        let input = sheet.prompt.read(cx);
        if input.is_composing() {
            return;
        }
        let abandon = (discard && sheet.discarding) || input.value().is_empty();
        if abandon {
            w.focus(&self.focus, cx);
            self.background.sheet = None;
        } else if sheet.discarding {
            sheet.discarding = false;
            sheet.prompt.update(cx, |input, cx| input.focus(w, cx));
        } else {
            sheet.discarding = true;
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub(in crate::desk::ui) fn background_sheet(
        &self,
        body: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let LaunchSheet {
            seen,
            jobs,
            prompt,
            discarding,
        } = self.background.sheet.as_ref().expect("review");
        let root = self
            .background_root(cx)
            .on_key_down(cx.listener(|app, e: &gpui_kit::KeyDownEvent, w, cx| {
                if e.keystroke.key != "escape"
                    || app
                        .background
                        .sheet
                        .as_ref()
                        .is_some_and(|s| s.prompt.read(cx).is_composing())
                {
                    return;
                }
                if !e.is_held {
                    app.cancel_launch(false, w, cx);
                }
                cx.stop_propagation();
            }))
            .child(self.header(width, cx))
            .child(body)
            .children(crate::components::backdrop::layer(true));
        if *discarding {
            let confirm =
                dialog_surface("discard-background-draft")
                    .child(title("放弃交付要求？").text_size(px(15.)))
                    .child(caption("文字尚未发送。放弃后无法恢复。"))
                    .child(
                        row()
                            .justify_end()
                            .child(button("keep-prompt", "继续编辑").on_click(
                                cx.listener(|app, _, w, cx| app.cancel_launch(false, w, cx)),
                            ))
                            .child(
                                button("discard-prompt", "放弃文字")
                                    .text_color(rgb(colors().red))
                                    .on_click(
                                        cx.listener(|app, _, w, cx| app.cancel_launch(true, w, cx)),
                                    ),
                            ),
                    );
            return root.child(dialog_overlay(confirm));
        }
        let stale = self.launch_stale(seen, jobs);
        let bytes = prompt.read(cx).value().trim().len();
        let composing = prompt.read(cx).is_composing();
        let long = bytes > INSTRUCTION_LIMIT;
        let mut pinned = None;
        let mut list = column().flex_none().gap_2();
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
            let labels: Vec<_> = r
                .item
                .blocks()
                .map(|b| {
                    format!(
                        "{} {}",
                        b.start.with_timezone(&self.shown.zone).format("%m/%d"),
                        agenda::time_label(&self.shown, b)
                    )
                })
                .collect();
            let block = if labels.is_empty() {
                "未排期".into()
            } else {
                labels.join("、")
            };
            let due = r
                .item
                .due
                .map(|d| format!(" · {d} 截止"))
                .unwrap_or_default();
            let details = format!(
                "{} · {}\n{}\n计划　{block}{due}",
                program,
                job.destination(),
                r.item.title
            );
            let summary = column()
                .id(("background-target", index))
                .flex_none()
                .min_w_0()
                .gap(px(2.))
                .tooltip(move |w, cx| calendar::hover_note(&details).build(w, cx))
                .child(
                    row()
                        .flex_none()
                        .child(
                            div()
                                .max_w(gpui_kit::relative(0.56))
                                .truncate()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(program),
                        )
                        .child(caption(job.destination()).flex_1().min_w_0().truncate()),
                )
                .child(
                    row()
                        .flex_none()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .child(crate::reading::inline(&r.item.title)),
                        )
                        .child(
                            caption(format!("计划　{block}{due}"))
                                .text_size(px(11.))
                                .max_w(gpui_kit::relative(0.48))
                                .truncate(),
                        ),
                );
            if jobs.len() == 1 {
                pinned = Some(summary);
            } else {
                list = list.child(summary);
            }
            if let Some((result, feedback)) = job.returned_result(&self.shown) {
                let selected = job.revising();
                let toggle = action_button(
                    ("retry-source", index),
                    if selected {
                        "已附上 · 移除"
                    } else {
                        "附上共享记录与意见"
                    },
                    selected,
                );
                list = list
                    .child(div().h(px(1.)).my_1().bg(rgb(colors().rule)))
                    .child(
                        row()
                            .justify_between()
                            .child(caption("紧邻的退回记录 · 可能已截取"))
                            .child(toggle.on_click(cx.listener(move |app, _, _, cx| {
                                if let Some(sheet) = app.background.sheet.as_mut()
                                    && let Some(job) = sheet.jobs.get_mut(index)
                                {
                                    if let Err(e) = job.set_revising(&app.shown, !selected) {
                                        app.error = Some(e.to_string());
                                    }
                                    cx.notify();
                                }
                            }))),
                    )
                    // Consent must show exactly what the next program receives,
                    // including link destinations and literal command text.
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(22.))
                            .child(format!("复核意见　{feedback}")),
                    )
                    .child(caption(result).line_height(px(20.)));
            }
        }
        let mut buttons = pane::footer().flex_wrap().justify_end().child(
            button(
                "cancel-launch",
                if jobs.is_empty() {
                    "放弃文字"
                } else {
                    "取消"
                },
            )
            .on_click(cx.listener(|app, _, w, cx| app.cancel_launch(false, w, cx))),
        );
        if jobs.is_empty() {
            buttons = buttons.child(primary_button("copy-unlaunched", "复制要求").on_click(
                cx.listener(|app, _, _, cx| {
                    if let Some(LaunchSheet {
                        seen, jobs, prompt, ..
                    }) = &app.background.sheet
                        && jobs.is_empty()
                        && seen.same_scope(&app.shown)
                    {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                            prompt.read(cx).value().to_string(),
                        ));
                        app.notice = Some("交付要求已复制。请重新核对工作和技能。".into());
                        cx.notify();
                    }
                }),
            ));
        } else if !stale && !long && !composing {
            buttons = buttons.child(
                primary_button(
                    "launch-background",
                    if jobs.len() > 1 {
                        "并行启动"
                    } else {
                        "启动"
                    },
                )
                .on_click(cx.listener(|app, _, w, cx| {
                    if let Some(LaunchSheet {
                        seen,
                        jobs,
                        prompt,
                        discarding,
                    }) = app.background.sheet.as_ref()
                    {
                        let input = prompt.read(cx);
                        if *discarding
                            || input.is_composing()
                            || input.value().trim().len() > INSTRUCTION_LIMIT
                            || app.launch_stale(seen, jobs)
                        {
                            cx.notify();
                            return;
                        }
                    }
                    if let Some(LaunchSheet {
                        seen,
                        mut jobs,
                        prompt,
                        ..
                    }) = app.background.sheet.take()
                    {
                        let text = prompt.read(cx).value();
                        for j in &mut jobs {
                            j.set_instruction(&text);
                            j.set_skills(&app.agents.jobs);
                        }
                        app.agents.jobs.clear();
                        w.focus(&app.focus, cx);
                        app.submit(
                            Source::Background(BackgroundAction::Start(
                                seen,
                                jobs,
                                text.to_string(),
                            )),
                            w,
                            cx,
                        );
                    }
                })),
            );
        }
        // Only the body scrolls. The destination, the effect of starting and
        // the explicit actions stay readable on the smallest desktop window.
        let mut panel = dialog_surface("agent-review-sheet")
            .w(px(560.))
            .p_0()
            .h(px((height * 0.85).min(if jobs.is_empty() {
                270.
            } else {
                496.
            })))
            .overflow_hidden()
            .gap(px(9.))
            .child(
                pane::header(if jobs.is_empty() {
                    "未派发 · 保留了交付要求".to_owned()
                } else {
                    format!("在后台运行 {} 项工作", jobs.len())
                })
                .child(
                    caption(format!("{} · {}", self.shown.view.date, self.shown.zone))
                        .max_w(px(168.))
                        .truncate(),
                ),
            )
            .children(pinned.map(|row| row.px_4()));

        let mut content = column()
            .id("review-body")
            .px_4()
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .gap_2();
        let paragraph = |text: &str| {
            caption(text.to_owned())
                .whitespace_normal()
                .line_height(px(19.))
                .flex_none()
        };
        if jobs.is_empty() {
            content = content
                .child(paragraph(
                    "工作区已更新或离线。请先复制文字，再重新核对工作、接收方和技能。",
                ))
                .child(
                    Textarea::new(prompt)
                        .bg(rgb(colors().field))
                        .aria_label("未派发的交付要求")
                        .w_full()
                        .h(px(110.))
                        .flex_none(),
                );
        } else {
            let (summary, ink) = if stale {
                ("工作已变化，请取消后重新核对。", colors().red)
            } else if long {
                ("交付要求超过 4,096 字节，请缩短后再发送。", colors().red)
            } else {
                (
                    "可能联网计费。关窗后继续，文字成果会写入工作，能读此工作的人可见。",
                    colors().amber,
                )
            };
            panel = panel.child(paragraph(summary).px_4().text_color(rgb(ink)));
            content = content.child(list);
            content = content
                .child(Textarea::new(prompt).bg(rgb(colors().field)).aria_label("本次交付要求").w_full().h(px(78.)).flex_none())
                .child(row().flex_none().flex_wrap().child(self.skill_button(true,cx))
                    .child(caption(format!("{bytes} / 4,096 字节 · 不计首尾空白")).text_size(px(11.))))
                .child(paragraph("每项分别发送标题、计划、截止日和就绪状态，实际执行单独计时。默认不附对话和历史。技能按批次使用，修订材料仅附给对应工作。后台不提供工作台工具和计划起草。"))
                .child(paragraph(RESULT_NOTICE).text_color(rgb(colors().amber)));
        }
        root.child(dialog_overlay(panel.child(content).child(buttons)))
    }
}
