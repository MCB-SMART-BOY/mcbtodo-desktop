//! /btw never enters send(), the conversation archive or the usual queue.
//! The SDK's transient resource path disables tools, edits and continuation.
//! Only the typed question goes into the projection. It has no file reader.
use super::*;
use crate::components::{action_button, caption, colors, column, row};
use gpui_kit::{
    ClipboardItem, Div, InteractiveElement, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, rgb,
};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "linux")]
const MAX_ACTIVE: usize = 3;
const REFUSED: &str = "未发送旁问。请使用已保存的受限模型服务，并核对程序、模型和权限。";
#[cfg(target_os = "linux")]
const CANCELLED: &str = "已取消，旁问未发出。";
#[cfg(target_os = "linux")]
const STOP_UNKNOWN: &str = "已请求停止旁问，未收到完整答复。请核对程序记录，未自动重发。";
#[cfg(target_os = "linux")]
const UNCERTAIN: &str = "旁问未取得可核对的回答，可能已发出。请核对连接，未自动重发。";

pub(super) struct Aside {
    id: Id,
    question: String,
    destination: String,
    stop: Arc<AtomicBool>,
    desk: Option<Arc<Desk>>,
    result: Option<Result<String, &'static str>>,
}

impl Drop for Aside {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(desk) = &self.desk {
            desk.cancel_agent();
        }
    }
}

#[cfg(target_os = "linux")]
fn selection(desk: &Desk) -> Option<AgentSelection> {
    if desk.agent_project().is_some() || desk.agent_access().blocked(true).is_some() {
        return None;
    }
    let (model, false) = desk.active_model()? else {
        return None;
    };
    Some(AgentSelection::Service {
        agent: desk.agent_name().into(),
        service: desk.active_service_id()?,
        endpoint: desk.active_endpoint()?.into(),
        model: model.into(),
    })
}

#[cfg(target_os = "linux")]
fn prepare(source: &Desk, route: AgentSelection) -> anyhow::Result<Arc<Desk>> {
    anyhow::ensure!(
        source
            .agent_programs()?
            .iter()
            .any(|p| p.name == source.agent_name() && ui::AgentKit::supports_service(p)),
        REFUSED
    );
    let mut fresh = source.independent_view();
    anyhow::ensure!(!fresh.refresh_agent_access(), REFUSED);
    fresh.execute(DeskAction::Agent(route.clone()))?;
    anyhow::ensure!(
        selection(&fresh) == Some(route) && fresh.conversation_id() != source.conversation_id(),
        REFUSED
    );
    Ok(Arc::new(fresh))
}

#[cfg(target_os = "linux")]
fn question(
    desk: Arc<Desk>,
    id: Id,
    text: String,
    stop: Arc<AtomicBool>,
) -> Result<String, &'static str> {
    use mcbtodo_client::vault::{Resource, Selection};
    let cancelled = Arc::clone(&stop);
    let input = Resource::new(
        Selection::Live {
            mount: id,
            key: "aside".into(),
        },
        "本次旁问".into(),
        "text/plain".into(),
        move || {
            anyhow::ensure!(!cancelled.load(Ordering::Acquire), CANCELLED);
            Ok(text.clone())
        },
    );
    let turn = desk.review_for_agent(&input).map_err(|_| {
        if stop.load(Ordering::Acquire) {
            CANCELLED
        } else {
            REFUSED
        }
    })?;
    if stop.load(Ordering::Acquire) {
        return Err(CANCELLED);
    }
    let answer = turn.ask("请仅用文字回答材料中的问题。不执行操作，不调用工具。");
    aside_outcome(answer.ok(), stop.load(Ordering::Acquire))
}

#[cfg(target_os = "linux")]
fn aside_outcome(answer: Option<String>, stop_requested: bool) -> Result<String, &'static str> {
    answer
        .filter(|s| !s.trim().is_empty())
        .ok_or(if stop_requested {
            STOP_UNKNOWN
        } else {
            UNCERTAIN
        })
}

impl Turns {
    pub(super) fn aside_count(&self) -> usize {
        self.asides
            .values()
            .flatten()
            .filter(|a| a.result.is_none())
            .count()
    }

    pub(super) fn stop_asides(&self) -> bool {
        let mut busy = false;
        for row in self
            .asides
            .values()
            .flatten()
            .filter(|a| a.result.is_none())
        {
            busy = true;
            row.stop.store(true, Ordering::Release);
            if let Some(desk) = &row.desk {
                desk.cancel_agent();
            }
        }
        busy
    }
}

impl Workbench {
    #[cfg(not(target_os = "linux"))]
    pub(in crate::desk) fn ask_aside(&mut self, _: String, _: &mut Window, cx: &mut Context<Self>) {
        self.error = Some(REFUSED.into());
        cx.notify();
    }

    #[cfg(target_os = "linux")]
    pub(in crate::desk) fn ask_aside(
        &mut self,
        text: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat = self.shown.conversation_id();
        let text = text.trim().to_string();
        let route = selection(&self.shown);
        let problem =
            if text.is_empty() || text.len() > 4096 || text.contains('\0') {
                Some("请在 /btw 后输入 1 到 4096 字节的文字。")
            } else if self.shown.agent_name() == "local" {
                Some("旁问需要已保存的模型服务。请先在会话中选择程序和模型。")
            } else if route.is_none() {
                Some(REFUSED)
            } else if !self.plain_question(cx) || (self.sending && self.live.is_none()) {
                Some("旁问只发送文字。请移除附件、工作和技能，并核对当前会话。")
            } else if self.turns.asides.get(&chat).is_some_and(|rows| {
                rows.iter().filter(|r| r.result.is_none()).count() >= MAX_ACTIVE
            }) {
                Some("已有三条旁问在回答，请稍后再试。")
            } else {
                None
            };
        if let Some(problem) = problem {
            self.error = Some(problem.into());
            cx.notify();
            return;
        }
        let Some(route) = route else {
            return;
        };
        let id = Id::new_v4();
        let stop = Arc::new(AtomicBool::new(false));
        let origin = Arc::clone(&self.shown);
        let agent = self.turns.selection.get(&chat).copied();
        let generation = self.turns.generation;
        let (model, _) = origin.active_model().unwrap_or_default();
        let rows = self.turns.asides.entry(chat).or_default();
        rows.push(Aside {
            id,
            question: text.clone(),
            destination: format!("{} · {model}", origin.agent_name()),
            stop: Arc::clone(&stop),
            desk: None,
            result: None,
        });
        self.error = None;
        self.input.update(cx, |s, cx| s.set_value("", w, cx));
        self.draft = None;
        cx.spawn(async move |this, cx| {
            let ready = cx
                .background_spawn(async move { prepare(&origin, route) })
                .await;
            let answer = match ready {
                Ok(desk) => {
                    let admitted = this.update(cx, |app, _| {
                        if generation != app.turns.generation
                            || agent != app.turns.selection.get(&chat).copied()
                            || app.offline.is_some()
                        {
                            return None;
                        }
                        let row = app
                            .turns
                            .asides
                            .get_mut(&chat)?
                            .iter_mut()
                            .find(|a| a.id == id)?;
                        if app.read_denied
                            || !Observation::capture(&desk).same_scope(&app.shown)
                            || row.stop.load(Ordering::Acquire)
                        {
                            return None;
                        }
                        row.desk = Some(Arc::clone(&desk));
                        Some(())
                    });
                    if !matches!(admitted, Ok(Some(()))) {
                        Err(if stop.load(Ordering::Acquire) {
                            CANCELLED
                        } else {
                            REFUSED
                        })
                    } else {
                        cx.background_spawn(async move { question(desk, id, text, stop) })
                            .await
                    }
                }
                Err(_) => Err(REFUSED),
            };
            let _ = this.update(cx, |app, cx| {
                if let Some(row) = app
                    .turns
                    .asides
                    .get_mut(&chat)
                    .and_then(|a| a.iter_mut().find(|a| a.id == id))
                {
                    row.desk = None;
                    // A stop request racing an authenticated reply must not
                    // destroy that reply. Never reveal it to a different owner.
                    row.result = Some(
                        if app.read_denied
                            || generation != app.turns.generation
                            || agent != app.turns.selection.get(&chat).copied()
                            || app.offline.is_some()
                        {
                            Err("工作区或连接已变化，旁问内容已隐藏。请核对原程序记录。")
                        } else {
                            answer
                        },
                    );
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::desk) fn aside_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.read_denied {
            return None;
        }
        let chat = self.shown.conversation_id();
        let rows = self.turns.asides.get(&chat)?.iter().rev();
        let mut panel = column()
            .gap_2()
            .min_h(px(0.))
            .max_h(px(185.))
            .id("aside-answers")
            .overflow_y_scroll();
        for item in rows {
            let id = item.id;
            let pending = item.result.is_none();
            let body = match &item.result {
                Some(Ok(reply)) if item.stop.load(Ordering::Acquire) => column()
                    .child(caption("已请求停止，仍收到回复"))
                    .child(Self::aside_body(id, reply))
                    .into_any_element(),
                Some(Ok(reply)) => Self::aside_body(id, reply).into_any_element(),
                Some(Err(problem)) => caption(*problem)
                    .text_color(rgb(colors().amber))
                    .into_any_element(),
                None if item.stop.load(Ordering::Acquire) => {
                    caption("正在停止…").into_any_element()
                }
                None => caption("正在回答…").into_any_element(),
            };
            let copy = item.result.as_ref().and_then(|r| r.as_ref().ok()).map(|_| {
                action_button(format!("copy-aside-{id}"), "复制", false).on_click(cx.listener(
                    move |app, _, _, cx| {
                        if !app.read_denied
                            && app.shown.conversation_id() == chat
                            && let Some(Ok(text)) = app
                                .turns
                                .asides
                                .get(&chat)
                                .and_then(|rows| rows.iter().find(|r| r.id == id))
                                .and_then(|r| r.result.as_ref())
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        }
                    },
                ))
            });
            let button = action_button(
                format!("aside-{id}"),
                if pending { "停止旁问" } else { "关闭" },
                false,
            )
            .on_click(cx.listener(move |app, _, _, cx| {
                if app.read_denied || app.shown.conversation_id() != chat {
                    return;
                }
                if let Some(rows) = app.turns.asides.get_mut(&chat) {
                    if let Some(pos) = rows.iter().position(|row| row.id == id) {
                        if pending {
                            let row = &rows[pos];
                            row.stop.store(true, Ordering::Release);
                            if let Some(desk) = &row.desk {
                                desk.cancel_agent();
                            }
                        } else {
                            rows.remove(pos);
                        }
                    }
                    if rows.is_empty() {
                        app.turns.asides.remove(&chat);
                    }
                    cx.notify();
                }
            }));
            panel = panel.child(
                column()
                    .gap_1()
                    .flex_none()
                    .min_w(px(0.))
                    .child(
                        row()
                            .child(
                                caption(format!("旁问 · {} · 不写入对话", item.destination))
                                    .truncate()
                                    .flex_1()
                                    .min_w(px(0.)),
                            )
                            .children(copy)
                            .child(button),
                    )
                    .child(
                        row().justify_end().child(
                            div()
                                .max_w(gpui_kit::relative(0.88))
                                .text_right()
                                .rounded_md()
                                .px_2()
                                .py_1()
                                .bg(rgb(colors().panel))
                                .min_w_0()
                                .child(crate::reading::written(
                                    format!("aside-question-{id}"),
                                    &item.question,
                                )),
                        ),
                    )
                    .child(
                        row().child(
                            div()
                                .min_w_0()
                                .max_w(gpui_kit::relative(0.88))
                                .rounded_md()
                                .px_2()
                                .py_1()
                                .bg(rgb(colors().panel))
                                .child(body),
                        ),
                    ),
            );
        }
        Some(div().min_h(px(0.)).child(panel))
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn side_answers_are_never_overwritten_by_stop_intent() {
    assert_eq!(
        aside_outcome(Some("答复".to_owned()), true).as_deref(),
        Ok("答复")
    );
    assert_eq!(aside_outcome(None, true), Err(STOP_UNKNOWN));
    assert_eq!(aside_outcome(Some(" ".to_owned()), false), Err(UNCERTAIN));
}
