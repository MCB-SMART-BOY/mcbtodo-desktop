//! A member window always authenticates with a separate service-issued
//! credential. A display name is never accepted as an authentication input.
use super::*;

pub(super) enum Review {
    Add(Entity<InputState>),
    Open(Id),
    Close(Id, Id),
}

enum Request {
    Add(String),
    Open(Id),
    Close(Id, Id),
}

impl Request {
    fn apply(self, desk: &Desk, list: &ScopeAccess) -> anyhow::Result<String> {
        Ok(match self {
            Self::Add(name) => {
                desk.add_workspace_member(list, &name)?;
                "账号已创建，尚未授权。请在成员旁选择「授权…」。".into()
            }
            Self::Open(user) => {
                let id = desk.open_member_window(list, user)?;
                format!("已启动独立窗口 · 会话 {}", &id.to_string()[..8])
            }
            Self::Close(user, id) => {
                desk.revoke_member_session(list, user, id)?;
                "已撤销此会话，其他会话和授权保持不变。".into()
            }
        })
    }
}

impl Workbench {
    fn submit_member(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.offline.is_some()
            || self.lost_access()
            || !self.shown.is_owner()
            || self.shown.session_id().is_some()
        {
            return;
        }
        let Some(page) = self.settings.as_mut().map(|s| &mut s.access.grants) else {
            return;
        };
        if page.pending.is_some() || !page.current(&self.shown) {
            return;
        }
        let Some(list) = page.snapshot.clone() else {
            return;
        };
        if list.scope != self.shown.scope
            || list.cursor.root != self.shown.view.cursor.root
            || list.cursor.epoch != self.shown.view.cursor.epoch
        {
            return;
        }
        let request = match &page.account {
            Some(Review::Add(input)) => {
                let name = input.read(cx).value().trim().to_owned();
                if name.is_empty()
                    || name.len() > 4096
                    || name.chars().any(char::is_control)
                    || list.users.iter().any(|u| u.name == name)
                {
                    page.message = Some("请填写未使用的账号名称，最多 4096 字节。".into());
                    cx.notify();
                    return;
                }
                Request::Add(name)
            }
            Some(Review::Open(user)) => Request::Open(*user),
            Some(Review::Close(user, id)) => Request::Close(*user, *id),
            None => return,
        };
        let desk = self.shown.clone();
        let token = Id::new_v4();
        page.pending = Some(token);
        page.account = None;
        w.focus(&self.focus, cx);
        cx.spawn_in(w, async move |this, cx| {
            let (message, result) = cx
                .background_spawn(async move {
                    let message = request.apply(&desk, &list).unwrap_or_else(|e| {
                        format!(
                            "{}请核对成员和会话列表。",
                            crate::workspace_client::message(&e)
                        )
                    });
                    let result = desk.scope_access().map(|list| {
                        let sessions = desk.member_sessions(&list).ok();
                        (list, sessions)
                    });
                    (message, result)
                })
                .await;
            let _ = this.update_in(cx, |app, _, cx| {
                if let Some(page) = app.settings.as_mut().map(|s| &mut s.access.grants)
                    && page.pending == Some(token)
                {
                    if !page.same_caller(&app.shown) {
                        *page = Grants::default();
                        cx.notify();
                        return;
                    }
                    page.pending = None;
                    page.snapshot = None;
                    page.sessions = None;
                    page.message = Some(message);
                    if let Ok((list, sessions)) = result {
                        page.snapshot = Some(list);
                        page.sessions = sessions;
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn member_controls(
        &self,
        page: &Grants,
        list: &ScopeAccess,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = column().gap_1().child(
            row()
                .child(section("成员与会话"))
                .child(div().flex_1())
                .child(
                    button("add-member", "创建账号…").on_click(cx.listener(|app, _, w, cx| {
                        let field = cx.new(|cx| InputState::new(w, cx).placeholder("账号名称"));
                        field.update(cx, |f, cx| f.focus(w, cx));
                        app.change_grants(cx, |g| {
                            g.message = None;
                            g.account = Some(Review::Add(field));
                        })
                    })),
                ),
        );
        let Some(sessions) = &page.sessions else {
            return body.child(caption("有效会话尚未同步，请刷新。"));
        };
        if !sessions.is_empty() {
            body = body.child(caption(format!(
                "本范围有效普通会话 · {} 个",
                sessions.len()
            )));
        }
        for session in sessions {
            let id = session.id;
            let user = session.user;
            body = body.child(
                row()
                    .gap_1()
                    .child(
                        column()
                            .min_w_0()
                            .flex_1()
                            .child(caption(member(&self.shown, list, user)).truncate())
                            .child(mono(id.to_string()).text_size(px(11.))),
                    )
                    .child(
                        control(format!("close-{id}"))
                            .child("撤销会话…")
                            .text_color(rgb(colors().red))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.change_grants(cx, |g| g.account = Some(Review::Close(user, id)))
                            })),
                    ),
            );
        }
        body
    }

    pub(super) fn member_review(
        &self,
        list: &ScopeAccess,
        review: &Review,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut content = column().gap_2();
        let title = match review {
            Review::Add(field) => {
                content = content
                    .child(section("创建工作区账号"))
                    .child(
                        Input::new(field)
                            .bg(gpui_kit::rgb(crate::appearance::colors().field))
                            .aria_label("账号名称")
                            .w_full(),
                    )
                    .child(caption("账号在整个库中可用。创建后没有权限，需另行授权。"));
                "确认创建"
            }
            Review::Open(user) | Review::Close(user, _) => {
                let Some(person) = list.users.iter().find(|u| u.id == *user) else {
                    return caption("请选择现有账号。");
                };
                content = content
                    .child(person.name.clone())
                    .child(mono(user.to_string()))
                    .child(caption(scope_caption(&self.shown, list.scope)));
                if let Review::Close(_, id) = review {
                    content = content
                        .child(caption("仅撤销以下会话，窗口会失去访问权限。"))
                        .child(mono(id.to_string()));
                    "确认撤销会话"
                } else {
                    content=content.child(caption(Workbench::ordinary_summary(list, *user)))
                        .child(caption("用此成员的现有授权打开独立窗口。窗口内操作将记在此成员名下。"))
                        .child(caption("请先关闭成员窗口，以便自动撤销会话。若先退出库主程序，可重新打开此页手动撤销。"));
                    "确认打开"
                }
            }
        };
        content.child(
            row()
                .justify_end()
                .gap_1()
                .child(control("member-cancel").child("取消").on_click(cx.listener(
                    |app, _, w, cx| {
                        w.focus(&app.focus, cx);
                        app.change_grants(cx, |g| {
                            g.account = None;
                            g.message = None;
                        });
                    },
                )))
                .child(
                    primary_button("member-confirm", title).on_click(cx.listener(
                        |app, event: &gpui_kit::ClickEvent, w, cx| {
                            if event.click_count() == 1 {
                                app.submit_member(w, cx)
                            }
                        },
                    )),
                ),
        )
    }
}
