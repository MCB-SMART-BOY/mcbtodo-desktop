//! The current scope comes from the active board. Agent history, device evidence
//! and live approvals have independent lifetimes and never imply one another.
use super::*;
use chrono::{DateTime, Utc};
use mcbtodo_client::desk::{Performer, Run, RunStatus};

mod center;
#[cfg(target_os = "linux")]
mod launch;
mod queue;
#[cfg(target_os = "linux")]
pub(in crate::desk) use launch::BackgroundAction;
#[cfg(target_os = "linux")]
use mcbtodo_client::desk::{BackgroundJob, BackgroundState};

type RunKey = (Id, Id);

#[cfg(target_os = "linux")]
const RESULT_NOTICE: &str = "结果正文最多保留 8192 个 UTF-8 字节，超出部分可能被截断。断线后请先核对原程序、共享记录和回执，有暂存时可补记，无需重新发送。";
#[cfg(target_os = "linux")]
const INTERRUPTED_NOTICE: &str =
    "本机未发现可补记的结果，外部执行状态未知。请先核对原程序、共享记录和回执，避免重复启动。";

#[cfg(target_os = "linux")]
struct LaunchSheet {
    seen: Observation,
    jobs: Vec<BackgroundJob>,
    prompt: Entity<TextareaState>,
    discarding: bool,
}

#[derive(Default)]
pub(in crate::desk) struct Background {
    center: Option<center::Center>,
    returning: Option<center::ReturnTo>,
    locate: Option<(Observation, Id, RunKey)>,
    observed: Option<(Observation, DateTime<Utc>, usize)>,
    #[cfg(target_os = "linux")]
    sheet: Option<LaunchSheet>,
    #[cfg(target_os = "linux")]
    preparing: Option<Id>,
    #[cfg(target_os = "linux")]
    polling: Option<Id>,
    #[cfg(target_os = "linux")]
    device: Option<DeviceSnapshot>,
    #[cfg(target_os = "linux")]
    recovery: Option<RecoveryCheck>,
}

impl Background {
    pub(in crate::desk) fn has_review_draft(&self, cx: &App) -> bool {
        #[cfg(target_os = "linux")]
        if self.sheet.as_ref().is_some_and(|sheet| {
            let state = sheet.prompt.read(cx);
            !state.value().is_empty() || state.is_composing()
        }) {
            return true;
        }
        self.center.as_ref().is_some_and(|p| p.editing_review(cx))
    }

    pub(super) fn observed_time(&self, desk: &Desk) -> Option<String> {
        self.observed
            .as_ref()
            .filter(|(seen, _, _)| *seen == Observation::capture(desk))
            .map(|(_, at, _)| at.with_timezone(&desk.zone).format("%H:%M").to_string())
    }
    pub(super) fn viewing(&self) -> bool {
        self.center.is_some()
    }
    pub(in crate::desk) fn observed(&mut self, desk: &Desk) {
        let seen = Observation::capture(desk);
        if let Some((previous, at, _)) = &mut self.observed
            && *previous == seen
        {
            *at = Utc::now();
            return;
        }
        self.observed = Some((
            seen,
            Utc::now(),
            queue::Viewer::at(desk).count(&desk.view.rows),
        ));
    }
    #[cfg(target_os = "linux")]
    pub(super) fn reviewing(&self) -> bool {
        self.sheet.is_some()
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Evidence {
    Known(BackgroundState),
    Untracked,
    Unavailable,
}

#[cfg(target_os = "linux")]
struct DeviceSnapshot {
    seen: Observation,
    at: DateTime<Utc>,
    entries: HashMap<RunKey, Evidence>,
}

#[cfg(target_os = "linux")]
impl DeviceSnapshot {
    fn for_board(&self, desk: &Desk) -> bool {
        self.seen == Observation::capture(desk)
    }
}

#[cfg(target_os = "linux")]
impl Background {
    fn snapshot(&self, desk: &Desk) -> Option<&DeviceSnapshot> {
        self.device.as_ref().filter(|d| d.for_board(desk))
    }
    fn evidence(&self, desk: &Desk, key: RunKey) -> Option<Evidence> {
        self.snapshot(desk)?.entries.get(&key).copied()
    }
    pub(in crate::desk::ui) fn untracked(&self, desk: &Desk, item: Id, run: Id) -> bool {
        self.evidence(desk, (item, run)) == Some(Evidence::Untracked)
    }
}

impl Workbench {
    fn background_root(&self, cx: &mut Context<Self>) -> Div {
        window_content()
            .relative()
            .track_focus(&self.focus)
            .key_context(if self.background.viewing() {
                "DailyBackground DailyTaskCenter"
            } else {
                "DailyBackground"
            })
            .on_action(cx.listener(|app, _: &Exit, w, cx| {
                if app.can_close(w, cx) {
                    w.remove_window();
                }
            }))
    }

    pub(in crate::desk) fn poll_background(&mut self, cx: &mut Context<Self>) {
        if self.read_denied {
            self.background = Background::default();
            return;
        }
        self.sync_center(cx);
        #[cfg(target_os = "linux")]
        self.poll_device(cx);
    }

    pub(in crate::desk::ui) fn activity_strip(
        &self,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let rows = &self.shown.view.rows;
        let count = |s| {
            rows.iter()
                .filter(|r| !r.item.inbox && team::has_status(r, s))
                .map(|r| r.item.id)
                .collect::<std::collections::HashSet<_>>()
                .len()
        };
        let active = count(RunStatus::Running);
        let review = count(RunStatus::PendingReview);
        if active == 0 && review == 0 {
            return None;
        }
        let mut strip = row().flex_none().h(px(38.)).px_3().gap_1();
        if width > 535. {
            strip = strip.child(caption(
                if (self.sending && self.live.is_none()) || self.offline.is_some() {
                    "范围快照"
                } else {
                    "当前范围"
                },
            ));
        }
        for (label, filter, n, color) in [
            (
                "执行中",
                Filter::Running,
                active,
                crate::desk::ui::run_ink(RunStatus::Running),
            ),
            ("待复核", Filter::PendingReview, review, colors().amber),
        ] {
            if n == 0 && self.nav.filter != filter {
                continue;
            }
            let current = self.nav.filter == filter;
            let mut tab = control(label)
                .child(icon(
                    if filter == Filter::Running {
                        Icon::Progress
                    } else {
                        Icon::Clock
                    },
                    color,
                ))
                .child(format!("{label}  {n}"));
            if current {
                tab = tab
                    .bg(rgb(colors().select))
                    .text_color(rgb(colors().accent));
            }
            strip = strip.child(tab.on_click(cx.listener(move |app, _, w, cx| {
                if app.form.is_none() && !app.sending && !app.nav.multi && app.nav.shift.is_none() {
                    app.nav.filter = if current { Filter::All } else { filter };
                    app.clear_search(w, cx);
                    app.nav.reset_focus(Arc::make_mut(&mut app.shown));
                    cx.notify();
                }
            })));
        }
        if width > 395. {
            let mine = self
                .review_count()
                .map_or_else(|| "—".into(), |n| n.to_string());
            strip = strip.child(div().flex_1()).child(
                control("ongoing-jobs")
                    .child(format!("本人复核  {mine}"))
                    .text_color(rgb(colors().accent))
                    .on_click(cx.listener(|app, _, w, cx| app.open_my_reviews(w, cx))),
            );
        }
        Some(strip)
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, PartialEq, Eq)]
struct RecoveryCheck {
    seen: Observation,
    key: RunKey,
    state: BackgroundState,
}
#[cfg(target_os = "linux")]
impl Background {
    /// A first click can only arm a second, explicitly labelled action. This
    /// binds the visible observation and the pair, never an unseen file body.
    fn confirm_recovery(&mut self, expected: &RecoveryCheck, confirming: bool) -> bool {
        if !matches!(
            expected.state,
            BackgroundState::ResultSaved | BackgroundState::Interrupted
        ) {
            self.recovery = None;
            return false;
        }
        if !confirming {
            self.recovery = Some(expected.clone());
            return false;
        }
        self.recovery.take().as_ref() == Some(expected)
    }
}

#[cfg(target_os = "linux")]
fn external(run: &Run) -> bool {
    matches!(&run.executor, Performer::Agent(name)
        if !matches!(name.as_str(),"local"|team::SCHEDULE|team::DEPENDENCIES))
}

#[cfg(target_os = "linux")]
impl Workbench {
    /// Confirmation belongs to the visible surface. A return to the very same
    /// job after hiding it must still start with a fresh first click.
    pub(super) fn invalidate_stale_recovery(&mut self, width: f32) {
        let Some(check) = self.background.recovery.as_ref() else {
            return;
        };
        let visible = if let Some(panel) = &self.background.center {
            panel.shows_recovery(check.key)
        } else {
            self.team_writable()
                && self.shown.focus == Some(check.key.0)
                && self.panes(width).inspector
                && (self.nav.detail_expanded || self.team_panel.selected_run(&self.shown).is_some())
                && !self.panels.drawer
                && !self.scope_picker
                && self.palette.is_none()
                && self.lookup.is_none()
                && self.activity_focus.is_none()
                && !self.background.reviewing()
        };
        if !visible
            || self.settings.is_some()
            || self.account.is_some()
            || self.agents.showing()
            || self.close_focus.is_some()
            || self.team_panel.reading.is_some()
            || self.center_blocker().is_some()
            || !self.shown.can_write_work()
            || check.seen != Observation::capture(&self.shown)
            || self.background.evidence(&self.shown, check.key)
                != Some(Evidence::Known(check.state))
        {
            self.background.recovery = None;
        }
    }

    pub(in crate::desk::ui) fn device_attention_pending(&self) -> bool {
        self.background
            .snapshot(&self.shown)
            .is_some_and(|snapshot| {
                snapshot.entries.values().any(|e| {
                    matches!(
                        e,
                        Evidence::Known(
                            BackgroundState::Interrupted | BackgroundState::ResultSaved
                        ) | Evidence::Unavailable
                    )
                })
            })
    }

    pub(in crate::desk::ui) fn device_attention(&self) -> Vec<(Id, Id, bool, String)> {
        let Some(snapshot) = self.background.snapshot(&self.shown) else {
            return vec![];
        };
        let mut seen = std::collections::HashSet::new();
        self.shown
            .view
            .rows
            .iter()
            .filter_map(|r| {
                let run = r.item.execution.runs.last()?;
                let key = (r.item.id, run.id);
                if !seen.insert(key) {
                    return None;
                }
                let evidence = snapshot.entries.get(&key)?;
                let label = match evidence {
                    Evidence::Known(BackgroundState::ResultSaved) => {
                        "发现暂存，内容与共享状态尚未核验"
                    }
                    Evidence::Known(BackgroundState::Interrupted) => {
                        "未发现暂存，可能写入失败或超限。外部结果未知"
                    }
                    Evidence::Unavailable => "本机记录读取失败，等待重新核对",
                    _ => return None,
                };
                Some((
                    key.0,
                    key.1,
                    matches!(evidence, Evidence::Unavailable),
                    format!(
                        "{} · 第 {} 次执行\n{label} · 核对于 {}",
                        crate::reading::plain(&r.item.title),
                        r.item.execution.runs.len(),
                        snapshot
                            .at
                            .with_timezone(&self.shown.zone)
                            .format("%m/%d %H:%M %:z")
                    ),
                ))
            })
            .collect()
    }
    fn poll_device(&mut self, cx: &mut Context<Self>) {
        if self.offline.is_some() || !self.shown.can_write_work() {
            self.background.recovery = None;
            self.background.device = None;
            self.background.polling = None;
            return;
        }
        if self.background.polling.is_some() {
            return;
        }
        let desk = self.shown.clone();
        let running: Vec<_> = desk
            .view
            .rows
            .iter()
            .filter_map(|r| {
                let run = r.item.execution.runs.last()?;
                (r.item.home == desk.scope
                    && !r.item.inbox
                    && run.status == RunStatus::Running
                    && run.started_by == desk.user_id()
                    && external(run))
                .then_some((r.item.id, run.id))
            })
            .collect();
        if running.is_empty() {
            self.background.recovery = None;
            self.background.device = None;
            return;
        }
        let token = Id::new_v4();
        self.background.polling = Some(token);
        let seen = Observation::capture(&desk);
        cx.spawn(async move |this, cx| {
            let entries: HashMap<RunKey, Evidence> = cx
                .background_spawn(async move {
                    running
                        .into_iter()
                        .map(|key @ (item, run)| {
                            let evidence = match desk.background_state(item, run) {
                                Ok(Some(status)) => Evidence::Known(status),
                                Ok(None) => Evidence::Untracked,
                                Err(_) => Evidence::Unavailable,
                            };
                            (key, evidence)
                        })
                        .collect()
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.background.polling != Some(token) {
                    return;
                }
                app.background.polling = None;
                if seen == Observation::capture(&app.shown)
                    && !app.read_denied
                    && app.offline.is_none()
                    && app.shown.can_write_work()
                {
                    if let Some(check) = &app.background.recovery
                        && (check.seen != seen
                            || entries.get(&check.key) != Some(&Evidence::Known(check.state)))
                    {
                        app.background.recovery = None;
                    }
                    app.background.device = Some(DeviceSnapshot {
                        seen,
                        entries,
                        at: Utc::now(),
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::desk::ui) fn background_controls(
        &self,
        item: Id,
        run: Id,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = match self.background.evidence(&self.shown, (item, run)) {
            Some(Evidence::Known(state)) => state,
            Some(Evidence::Untracked) => return caption("本机未跟踪，不能判断进程状态。"),
            Some(Evidence::Unavailable) => {
                return caption("未能读取本机状态，将重试核对。").text_color(rgb(colors().amber));
            }
            None => return caption("正在核对本机状态…"),
        };
        let (message, action) = match state {
            BackgroundState::Running => ("本机进程运行中 · 已发出的内容无法撤回", "请求停止"),
            BackgroundState::Stopping => return caption("已请求停止，等待实际终态。"),
            BackgroundState::Finishing => return caption("正在收尾，等待共享记录。"),
            BackgroundState::Interrupted => (INTERRUPTED_NOTICE, "登记中断…"),
            BackgroundState::ResultSaved => (
                "发现暂存，内容和原提交状态尚未核验。补记会尝试共享其中的结果，不重新派发。",
                "按暂存补记…",
            ),
        };
        let mut controls = column()
            .gap_1()
            .child(caption(message).whitespace_normal().line_height(px(20.)));
        if let Some(reason) = self.center_blocker() {
            return controls.child(caption(reason).text_color(rgb(colors().amber)));
        }
        let seen = Observation::capture(&self.shown);
        let expected = RecoveryCheck {
            seen: seen.clone(),
            key: (item, run),
            state,
        };
        let confirming = self.background.recovery.as_ref() == Some(&expected);
        let action = if confirming {
            let Some(work) = self
                .shown
                .view
                .rows
                .iter()
                .map(|r| &r.item)
                .find(|work| work.id == item && work.home == self.shown.scope)
            else {
                return controls.child(caption("工作已变更，请重新核对。"));
            };
            let (note, confirm) = match state {
                BackgroundState::ResultSaved => (
                    "当前版本无法预览或锁定暂存正文、时间和结果。确认后会尝试读取提交时的文件，写入共享执行。可查看该工作的人可能读到文件内容。请先核对原程序和回执。不会重新调用程序。",
                    "确认补记到共享执行",
                ),
                BackgroundState::Interrupted => (
                    "将以人工确认时刻登记为停止。此操作不会停止外部程序，也不会恢复原始正文。请先核实外部程序结果。",
                    "确认登记中断",
                ),
                _ => return controls,
            };
            controls = controls
                .child(chat::rule())
                .child(title("核对共享变更").text_size(px(14.)))
                .child(
                    caption(format!(
                        "{} / {} · 第 {} 次 · 我发起\n工作编号 {item}\n执行编号 {run}",
                        self.shown.scope_label(),
                        work.title,
                        work.execution.runs.len()
                    ))
                    .whitespace_normal()
                    .line_height(px(20.)),
                )
                .child(
                    caption(note)
                        .whitespace_normal()
                        .line_height(px(20.))
                        .text_color(rgb(colors().amber)),
                )
                .child(button("cancel-job-control", "取消").on_click(cx.listener(
                    |app, _, _, cx| {
                        app.background.recovery = None;
                        cx.notify();
                    },
                )));
            confirm
        } else {
            action
        };
        controls = controls.child(
            button("job-control", action)
                .text_color(rgb(if state == BackgroundState::Running {
                    colors().red
                } else {
                    colors().accent
                }))
                .on_click(
                    cx.listener(move |app, event: &gpui_kit::ClickEvent, w, cx| {
                        if event.click_count() > 1 {
                            return;
                        }
                        if seen != Observation::capture(&app.shown)
                            || app.background.evidence(&app.shown, (item, run))
                                != Some(Evidence::Known(state))
                            || app.center_blocker().is_some()
                            || !app.shown.can_write_work()
                        {
                            app.background.recovery = None;
                            app.error = Some("运行或权限已变化，请重新核对。".into());
                            cx.notify();
                            return;
                        }
                        if state != BackgroundState::Running
                            && !app.background.confirm_recovery(&expected, confirming)
                        {
                            cx.notify();
                            return;
                        }
                        let action = if state == BackgroundState::Running {
                            BackgroundAction::Stop(seen.clone(), item, run)
                        } else {
                            BackgroundAction::Recover(seen.clone(), item, run, state)
                        };
                        app.background.recovery = None;
                        app.background.center = None;
                        app.submit(Source::Background(action), w, cx);
                    }),
                ),
        );
        controls
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::workspace::{Cursor, View};

    #[cfg(target_os = "linux")]
    #[test]
    fn delivery_guidance_distinguishes_body_size_from_missing_evidence() {
        assert!(RESULT_NOTICE.contains("8192") && RESULT_NOTICE.contains("UTF-8"));
        assert!(INTERRUPTED_NOTICE.contains("未知") && INTERRUPTED_NOTICE.contains("核对"));
        assert!(!INTERRUPTED_NOTICE.contains("字节"));
        assert!(!RESULT_NOTICE.replace(',', "").contains("4096"));
    }

    fn desk() -> Desk {
        let view = View {
            cursor: Cursor {
                root: Id::from_u128(1),
                epoch: Id::from_u128(2),
                seq: 3,
                digest: String::new(),
            },
            timezone: "UTC".into(),
            date: "2026-12-18".parse().unwrap(),
            rows: vec![],
        };
        Desk::from_view(
            "socket".into(),
            "vault".into(),
            chrono_tz::UTC,
            Some(view.date),
            view,
        )
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn device_errors_are_not_untracked_and_cannot_cross_work_or_observation() {
        let mut desk = desk();
        let [a, b, c, run] = [10, 11, 12, 13].map(Id::from_u128);
        let background = Background {
            device: Some(DeviceSnapshot {
                seen: Observation::capture(&desk),
                at: Utc::now(),
                entries: HashMap::from([
                    ((a, run), Evidence::Known(BackgroundState::ResultSaved)),
                    ((b, run), Evidence::Unavailable),
                    ((c, run), Evidence::Untracked),
                ]),
            }),
            ..Default::default()
        };
        assert_eq!(
            background.evidence(&desk, (a, run)),
            Some(Evidence::Known(BackgroundState::ResultSaved))
        );
        assert!(!background.untracked(&desk, b, run));
        assert!(background.untracked(&desk, c, run));
        Arc::make_mut(&mut desk.view).cursor.seq += 1;
        assert_eq!(background.evidence(&desk, (a, run)), None);
        assert!(!background.untracked(&desk, c, run));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn recovery_requires_one_explicit_confirmation_for_the_same_record_and_observation() {
        let mut desk = desk();
        let mut bg = Background::default();
        let check = RecoveryCheck {
            seen: Observation::capture(&desk),
            key: (Id::from_u128(11), Id::from_u128(12)),
            state: BackgroundState::ResultSaved,
        };
        assert!(!bg.confirm_recovery(&check, true));
        assert!(!bg.confirm_recovery(&check, false));
        assert!(!bg.confirm_recovery(
            &RecoveryCheck {
                key: (Id::from_u128(13), check.key.1),
                ..check.clone()
            },
            true
        ));
        assert!(!bg.confirm_recovery(&check, true));
        assert!(!bg.confirm_recovery(&check, false));
        let interrupted = RecoveryCheck {
            state: BackgroundState::Interrupted,
            ..check.clone()
        };
        assert!(!bg.confirm_recovery(&interrupted, true));
        assert!(!bg.confirm_recovery(&interrupted, false));
        Arc::make_mut(&mut desk.view).cursor.seq += 1;
        let next = RecoveryCheck {
            seen: Observation::capture(&desk),
            ..interrupted
        };
        assert!(!bg.confirm_recovery(&next, true));
        assert!(!bg.confirm_recovery(&next, false));
        assert!(bg.confirm_recovery(&next, true));
        assert!(!bg.confirm_recovery(&next, true));
    }

    #[test]
    fn historical_run_follows_its_own_work_only() {
        let mut desk = desk();
        let mut panel = inspect::TeamPanel::default();
        let [a, b, run] = [10, 11, 12].map(Id::from_u128);
        panel.reading = Some((b, run));
        panel.select_run(a, Some(run));
        assert!(panel.reading.is_none());
        desk.focus = Some(a);
        assert_eq!(panel.selected_run(&desk), Some(run));
        desk.focus = Some(b);
        assert_eq!(panel.selected_run(&desk), None);
        panel.select_run(b, None);
        desk.focus = Some(a);
        assert_eq!(panel.selected_run(&desk), None);
    }
}
