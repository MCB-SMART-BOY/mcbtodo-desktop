//! The user's workspace authority and the local input limits are independent.
//! A program is a way to act as this User, never a role or a principal.
use super::*;
use gpui_kit::component::Disableable as _;
use mcbtodo_client::desk::{AgentCapability, ScopeRight};
mod grants;

#[derive(Default)]
pub(super) struct AccessPage {
    pending: Option<Id>,
    error: Option<String>,
    pub(super) details: bool,
    grants: grants::Grants,
}

fn name(right: ScopeRight) -> &'static str {
    match right {
        ScopeRight::Read => "查看工作",
        ScopeRight::Notes => "读取范围说明",
        ScopeRight::Citations => "查看范围共享的跨库引用",
        ScopeRight::Draft => "草拟共享计划",
        ScopeRight::Decide => "调整、采纳与撤回计划",
        ScopeRight::Write => "直接编辑工作",
        ScopeRight::Delegate => "委托已有权限",
        ScopeRight::Tool => "批准 Agent 工具",
        ScopeRight::Manage => "管理工作区",
    }
}

fn capability(desk: &Desk, cap: AgentCapability) -> (&'static str, &'static str) {
    use AgentCapability::*;
    let access = desk.agent_access();
    match cap {
        Send => (
            "向 Agent 发送消息",
            "关闭后仍可在本机记录，并按已有权限处理工作。",
        ),
        Focus => (
            "附上当前工作",
            if !access.send {
                "先允许向 Agent 发送消息。"
            } else {
                "主动附加时发送标题、日期、时区、排期、截止与就绪状态。关闭后另起上下文，重开可续接原对话。"
            },
        ),
        Draft => (
            "将建议保存为共享草稿",
            if !desk.can_draft() {
                "当前身份未获草拟权限。"
            } else if !access.focus {
                "只有明确附上工作时，建议才能成为草稿。"
            } else {
                "仅限附上的工作。采纳与提交仍需单独确认。"
            },
        ),
        Tools => (
            "允许工具请求",
            if !desk.has_right(ScopeRight::Tool) {
                "当前身份未获工具审批权限。"
            } else if !access.send {
                "先允许向 Agent 发送消息。"
            } else if desk.active_model().is_some_and(|(_, personal)| personal) {
                "当前使用已有配置，工具不可用。"
            } else {
                "使用本机模型或启用审批的 ACP 时，逐次确认工具请求。外部终端和独立程序另行管理。"
            },
        ),
    }
}

impl Workbench {
    fn update_capability(
        &mut self,
        cap: AgentCapability,
        enable: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.settings.as_mut().map(|s| &mut s.access) else {
            return;
        };
        if panel.pending.is_some() || self.offline.is_some() {
            return;
        }
        let token = Id::new_v4();
        panel.pending = Some(token);
        panel.error = None;
        let mut desk = self.shown.clone();
        let seen = Observation::capture(&desk);
        cx.spawn_in(w, async move |this, cx| {
            let error = cx
                .background_spawn(async move {
                    Arc::make_mut(&mut desk)
                        .set_agent_capability(cap, enable)
                        .err()
                        .map(|e| e.to_string())
                })
                .await;
            let _ = this.update_in(cx, |app, _, cx| {
                if !seen.same_scope(&app.shown) {
                    return;
                }
                Arc::make_mut(&mut app.shown).refresh_agent_access();
                if let Some(s) = &mut app.settings
                    && s.access.pending == Some(token)
                {
                    s.access.pending = None;
                    s.access.error = error;
                }
                if !app.shown.agent_access().focus {
                    app.chat_share = None;
                }
                cx.refresh_windows();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn privacy(&self, members: bool, narrow: bool, cx: &mut Context<Self>) -> Vec<Div> {
        let page = &self.settings.as_ref().expect("settings").access;
        let desk = &self.shown;
        let access = desk.agent_access();
        let online = self.offline.is_none();
        let origin = if self.lost_access() {
            "无访问权限"
        } else if !online {
            "离线 · 待核实"
        } else if desk.is_owner() && desk.session_id().is_none() {
            "本机管理凭据"
        } else if desk.is_owner() {
            "管理会话"
        } else {
            "普通会话 · 范围授权"
        };
        let mut content = column()
            .gap_2()
            .child(
                row()
                    .child(icon(Icon::Lock, colors().muted))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(desk.user_name().to_owned()),
                    )
                    .child(caption(origin).flex_none())
                    .child(div().flex_1())
                    .when(!narrow, |r| {
                        r.child(icon(Icon::Scope, colors().muted)).child(
                            caption(scope_caption(desk, desk.scope))
                                .truncate()
                                .min_w_0(),
                        )
                    }),
            )
            .when(narrow, |c| {
                c.child(caption(scope_caption(desk, desk.scope)).truncate())
            })
            .child(rule());
        if self.lost_access() {
            return vec![content.child(caption("无法发送消息、附上工作、起草计划或批准工具。"))];
        }
        let mut groups = vec![content];
        if members && online {
            groups.push(self.grant_controls(&page.grants, cx));
        }
        if !members {
            content = column().gap_2().child(section("本机 Agent 限制")).child(
                caption("保存在本机，适用于你在本范围内的所有会话。更换程序或模型不会增加权限。")
                    .line_height(px(21.)),
            );
            if let Some(error) = &page.error {
                content = content.child(caption(error.clone()).text_color(rgb(colors().amber)));
            }
            if access.enabled(AgentCapability::Send).is_none() {
                content = content.child(
                    caption("无法读取权限设置，已停止外发。请检查本机状态目录。")
                        .text_color(rgb(colors().amber)),
                );
            }
            for cap in AgentCapability::ALL {
                let (label, hint) = capability(desk, cap);
                let mut line = row().py_1().gap_4().child(
                    column()
                        .flex_1()
                        .gap_1()
                        .child(label)
                        .child(caption(hint).line_height(px(21.))),
                );
                let authorized = match cap {
                    AgentCapability::Draft => desk.can_draft(),
                    AgentCapability::Tools => desk.has_right(ScopeRight::Tool),
                    _ => true,
                };
                if !authorized {
                    line = line.child(caption("未授权").flex_none());
                } else if let Some(value) = access.enabled(cap) {
                    let switch = Switch::new(label)
                        .accessibility_label(label)
                        .disabled(!online || page.pending.is_some())
                        .checked(value)
                        .on_change(cx.listener(move |app, next: &bool, w, cx| {
                            app.update_capability(cap, *next, w, cx)
                        }));
                    line = line
                        .child(caption(if value { "已开启" } else { "已关闭" }).flex_none())
                        .child(switch);
                }
                content = content.child(line);
            }
            groups.push(content);
            groups.push(column().gap_2().child(rule()).child(section("本机数据"))
            .child(caption("每个会话保留最近 100 条消息。关闭外发不会撤回已发送的内容，也不会删除服务端的对话记录。").line_height(px(21.))));
            return groups;
        }
        content = column().gap_2().child(
            control("inspect-rights")
                .justify_start()
                .px_0()
                .child(icon(
                    if page.details {
                        Icon::Down
                    } else {
                        Icon::Right
                    },
                    colors().muted,
                ))
                .child("查看我的范围权限")
                .on_click(cx.listener(|app, _, _, cx| {
                    if let Some(settings) = &mut app.settings {
                        settings.access.details = !settings.access.details;
                        cx.notify();
                    }
                })),
        );
        if page.details {
            for right in ScopeRight::ALL {
                let (status, ink) = if !online {
                    ("待核实", colors().muted)
                } else if desk.has_right(right) {
                    ("已授权", colors().jade)
                } else {
                    ("未授权", colors().muted)
                };
                content = content.child(
                    row()
                        .px_5()
                        .child(name(right))
                        .child(div().flex_1())
                        .child(caption(status).text_color(rgb(ink))),
                );
            }
        }
        groups.push(content);
        groups
    }
}
