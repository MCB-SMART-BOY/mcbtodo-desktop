//! A team's direct membership applies to every grant made to that scope,
//! including grants outside the currently selected project.
use super::*;

pub(super) const MANAGEMENT_LOSS: &str = "失去最后一条管理授权的账号会同时失去管理会话。请先核对接任者的管理票据，保留至少一个可登录的管理者。";

pub(super) fn label(desk: &Desk, id: Id) -> String {
    let path = scope_caption(desk, id);
    if path.is_empty() {
        format!("范围 {id}")
    } else {
        format!("{path} · #{:.8}", id.to_string())
    }
}

pub(super) fn roster(desk: &Desk, list: &ScopeAccess, members: impl Iterator<Item = Id>) -> Div {
    let names: Vec<_> = members.map(|id| member(desk, list, id)).collect();
    if names.is_empty() {
        caption("暂无成员。保留的团队授权将在成员加入时生效。")
    } else {
        caption(format!(
            "直接成员 · {} 人 · {}",
            names.len(),
            names.join("、")
        ))
        .line_height(px(20.))
    }
}

pub(super) struct Team {
    pub(super) id: Id,
    pub(super) members: BTreeSet<Id>,
    grants: Vec<Grant>,
    duties: Vec<mcbtodo_client::desk::Duty>,
    replacing: Option<Id>,
}

impl Team {
    fn manages(&self) -> bool {
        self.grants
            .iter()
            .any(|g| g.rights.contains(&ScopeRight::Manage))
    }

    fn impact(&self, desk: &Desk, list: &ScopeAccess) -> Div {
        let mut body = column()
            .gap_1()
            .child(format!("团队 · {}", label(desk, self.id)))
            .child(roster(desk, list, self.members.iter().copied()))
            .child(caption(format!(
                "名册变更会影响以下全部授权 · {} 条",
                self.grants.len()
            )));
        for grant in &self.grants {
            body = body.child(
                caption(format!(
                    "{} · {}",
                    label(desk, grant.scope),
                    rights_label(&grant.rights)
                ))
                .line_height(px(20.)),
            );
        }
        body
    }

    pub(super) fn review(
        &self,
        desk: &Desk,
        list: &ScopeAccess,
        remove: Option<Id>,
        add: Option<Id>,
    ) -> Div {
        let mut body = self.impact(desk, list);
        if let Some(id) = remove {
            body = body.child(format!("移出 · {}", member(desk, list, id)))
                .child(caption("离开者通过该团队取得和转授的权限会失效，其他独立授权保留。重新加入不会恢复原转授。").line_height(px(20.)));
            let duties: Vec<_> = self.duties.iter().filter(|d| d.user == id).collect();
            body=body.child(section("仍登记在离开者名下")).child(caption(format!("共 {} 条责任，包含其他范围。请在归属范围逐项改派，进行中的计时需原发起人结束或由管理者核实后停止。",duties.len())).line_height(px(20.)));
            for duty in duties {
                body = body.child(
                    caption(format!(
                        "{} · {} · {} · {} · {}",
                        label(desk, duty.home),
                        duty.title,
                        duty.work,
                        if duty.completed {
                            "已完成"
                        } else {
                            "未完成"
                        },
                        duty.role
                    ))
                    .line_height(px(20.)),
                );
            }
            body=body.child(caption("交接后请用接任账号打开归属范围，核对可写权限和「本人待复核」。仅换人不会改派。").line_height(px(20.)));
            if self.manages() {
                body = body.child(caption(MANAGEMENT_LOSS).line_height(px(20.)));
            }
        }
        if let Some(id) = add {
            body = body.child(format!("加入 · {}", member(desk, list, id)));
            if self.manages() {
                body = body.child(caption("加入后取得工作区管理资格，仍需另行签发管理票据。"));
            }
        }
        body.child(
            caption("一次提交变更名册。登录票据、历史操作和任务归属不会随成员转移。")
                .line_height(px(20.)),
        )
    }
}

impl Grants {
    fn roster_change(&mut self, remove: Option<Id>, add: Option<Id>) {
        if let Some(team) = &self.team {
            self.edit = Some(Change::Roster {
                team: team.id,
                remove,
                add,
            });
            self.reviewing = true;
        }
    }
}

impl Workbench {
    fn load_team(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.as_mut().map(|s| &mut s.access.grants) else {
            return;
        };
        if self.offline.is_some()
            || !self.shown.is_owner()
            || !page.current(&self.shown)
            || page.pending.is_some()
            || !page.teams_open
            || page.team.is_some()
        {
            return;
        }
        let Some(list) = page.snapshot.clone() else {
            return;
        };
        let token = Id::new_v4();
        let desk = self.shown.clone();
        page.pending = Some(token);
        page.message = None;
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let (members, grants) = desk.team_access_at(&list, id)?;
                    let duties = desk.team_duties_at(&list)?;
                    anyhow::Ok((members, grants, duties))
                })
                .await;
            let _ = this.update_in(cx, |app, _, cx| {
                if let Some(page) = app.settings.as_mut().map(|s| &mut s.access.grants)
                    && page.pending == Some(token)
                {
                    page.pending = None;
                    if !page.same_caller(&app.shown) {
                        *page = Grants::default();
                    } else {
                        match result {
                            Ok((members, grants, duties)) => {
                                page.team = Some(Team {
                                    id,
                                    members: members.into_iter().collect(),
                                    grants,
                                    duties,
                                    replacing: None,
                                })
                            }
                            Err(e) => {
                                page.snapshot = None;
                                page.message = Some(format!(
                                    "{}请刷新团队列表。",
                                    crate::workspace_client::message(&e)
                                ));
                            }
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn team_controls(
        &self,
        list: &ScopeAccess,
        team: Option<&Team>,
        cx: &mut Context<Self>,
    ) -> Div {
        let desk = &self.shown;
        let mut body = column().gap_2().child(
            row()
                .child(section("团队授权与交接"))
                .child(div().flex_1())
                .child(control("back-teams").child("返回").on_click(cx.listener(
                    |app, _, _, cx| {
                        app.change_grants(cx, |g| {
                            if g.team.take().is_none() {
                                g.teams_open = false;
                            }
                            g.message = None;
                        });
                    },
                ))),
        );
        let Some(team) = team else {
            body = body.child(
                caption("每个范围都可作为团队。仅名册中的直接成员取得团队授权。")
                    .line_height(px(20.)),
            );
            for (i, scope) in desk.scopes.iter().enumerate() {
                let id = scope.id;
                body = body.child(
                    row()
                        .child(div().min_w_0().flex_1().child(label(desk, id)))
                        .child(button(("team", i), "查看名册…").on_click(cx.listener(
                            move |app, _, w, cx| {
                                app.load_team(id, w, cx);
                            },
                        ))),
                );
            }
            return body;
        };
        let id = team.id;
        body = body.child(team.impact(desk, list)).child(
            row()
                .child(caption(format!("授权目标 · {}", label(desk, list.scope))).flex_1())
                .child(
                    button("give-team-access", "授权给团队…").on_click(cx.listener(
                        move |app, _, _, cx| {
                            app.change_grants(cx, |g| g.give(Subject::Team(id)));
                        },
                    )),
                ),
        );
        if team.manages() && list.scope != list.cursor.root {
            return body.child(caption("此团队持有管理权。请从根范围变更名册。"));
        }
        let replacing = team.replacing;
        if let Some(id) = replacing {
            body =
                body.child(
                    row()
                        .child(format!("选择接替 {} 的账号", member(desk, list, id)))
                        .child(div().flex_1())
                        .child(control("cancel-replacement").child("取消交接").on_click(
                            cx.listener(|app, _, _, cx| {
                                app.change_grants(cx, |g| {
                                    if let Some(team) = &mut g.team {
                                        team.replacing = None;
                                    }
                                });
                            }),
                        )),
                );
        } else {
            body = body.child(section("变更名册"));
        }
        for (i, account) in list.users.iter().enumerate() {
            let user = account.id;
            let mut line = row().child(div().min_w_0().flex_1().child(member(desk, list, user)));
            if team.members.contains(&user) {
                if replacing.is_some() {
                    continue;
                }
                line = line.child(control(("remove-team-member", i)).child("移出…").on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.change_grants(cx, |g| g.roster_change(Some(user), None));
                    }),
                ));
                if team.members.len() < list.users.len() {
                    line = line.child(button(("replace-team-member", i), "交接…").on_click(
                        cx.listener(move |app, _, _, cx| {
                            app.change_grants(cx, |g| {
                                if let Some(team) = &mut g.team {
                                    team.replacing = Some(user);
                                }
                            });
                        }),
                    ));
                }
            } else {
                line = line.child(
                    button(
                        ("add-team-member", i),
                        if replacing.is_some() {
                            "接替…"
                        } else {
                            "加入…"
                        },
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.change_grants(cx, |g| g.roster_change(replacing, Some(user)));
                    })),
                );
            }
            body = body.child(line);
        }
        body
    }
}
