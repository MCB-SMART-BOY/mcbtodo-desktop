//! Read the actual scope, then review each persistent authorization separately.
use super::*;
use mcbtodo_client::{
    GrantOutcome,
    desk::{GrantEdit, ScopeAccess},
    workspace::{Grant, Subject},
};
use std::collections::BTreeSet;
#[cfg(all(feature = "team", target_os = "linux"))]
mod members;
mod teams;

#[derive(Default)]
pub(super) struct Grants {
    open: bool,
    caller: Option<Observation>,
    pending: Option<Id>,
    message: Option<String>,
    snapshot: Option<ScopeAccess>,
    edit: Option<Change>,
    teams_open: bool,
    team: Option<teams::Team>,
    reviewing: bool,
    #[cfg(all(feature = "team", target_os = "linux"))]
    account: Option<members::Review>,
    #[cfg(all(feature = "team", target_os = "linux"))]
    sessions: Option<Vec<mcbtodo_client::workspace::SessionInfo>>,
}

impl super::AccessPage {
    pub(in crate::desk::ui::settings) fn dirty(&self) -> bool {
        #[cfg(all(feature = "team", target_os = "linux"))]
        if self.grants.account.is_some() {
            return true;
        }
        self.grants.edit.is_some()
    }
    pub(in crate::desk::ui::settings) fn blocked(&self) -> bool {
        self.pending.is_some()
            || self.grants.pending.is_some()
            || self.grants.reviewing
            || self.dirty()
    }
}

enum Change {
    Give {
        subject: Subject,
        rights: BTreeSet<ScopeRight>,
    },
    Revoke(Id),
    Roster {
        team: Id,
        remove: Option<Id>,
        add: Option<Id>,
    },
}

impl Change {
    fn apply(self, desk: &Desk, base: &ScopeAccess) -> Result<(), String> {
        use crate::workspace_client::{message, operation_message};
        use mcbtodo_client::workspace::{OperationEffect::Administration, Phase};
        let result = match self {
            Self::Give {
                subject: Subject::User(user),
                rights,
            } => desk.update_scope_access(base, GrantEdit::Give { user, rights }),
            Self::Give {
                subject: Subject::Team(team),
                rights,
            } => desk.grant_team_at(base, team, rights),
            Self::Revoke(id) => desk.update_scope_access(base, GrantEdit::Revoke(id)),
            Self::Roster { team, remove, add } => {
                return desk
                    .edit_team_at(base, team, remove, add)
                    .map_err(|e| message(&e));
            }
        };
        match result.map_err(|e| message(&e))? {
            GrantOutcome::Acknowledged(_) => Ok(()),
            GrantOutcome::NotSent(e) => Err(operation_message(Phase::NotSent, e, Administration)),
            GrantOutcome::Rejected(e) => Err(operation_message(Phase::Rejected, e, Administration)),
            _ => Err("授权结果未知，未重新提交。请核对授权和审计记录。".into()),
        }
    }
}

impl Grants {
    fn same_caller(&self, desk: &Desk) -> bool {
        self.caller
            .as_ref()
            .is_some_and(|seen| seen.same_scope(desk))
    }

    fn current(&self, desk: &Desk) -> bool {
        let head = &desk.view.cursor;
        self.same_caller(desk)
            && self.snapshot.as_ref().is_some_and(|list| {
                list.scope == desk.scope
                    && list.cursor.root == head.root
                    && list.cursor.epoch == head.epoch
                    && (list.cursor.seq > head.seq || list.cursor == *head)
            })
    }

    fn give(&mut self, subject: Subject) {
        self.edit = Some(Change::Give {
            subject,
            rights: [ScopeRight::Read].into(),
        });
        self.reviewing = false;
        self.message = None;
    }
}

fn select_right(rights: &mut BTreeSet<ScopeRight>, right: ScopeRight, checked: bool, root: bool) {
    use ScopeRight::*;
    match right {
        Manage if root => *rights = [if checked { Manage } else { Read }].into(),
        Read | Manage => {}
        _ if rights.contains(&Manage) && right != Delegate => {}
        _ if checked => {
            rights.insert(right);
        }
        _ => {
            rights.remove(&right);
        }
    }
}

// ScopeAccess contains active paths only. A separate grant to the same
// person survives, including grants received through a second team.
fn descendant_count(list: &ScopeAccess, id: Id) -> usize {
    let mut children = std::collections::HashMap::<Id, Vec<Id>>::new();
    for grant in &list.grants {
        if let Some(parent) = grant.parent {
            children.entry(parent).or_default().push(grant.id);
        }
    }
    let mut pending = vec![id];
    let mut count = 0;
    while let Some(next) = pending.pop() {
        if let Some(ids) = children.remove(&next) {
            count += ids.len();
            pending.extend(ids);
        }
    }
    count
}

fn subject_label(desk: &Desk, list: &ScopeAccess, subject: Subject) -> String {
    match subject {
        Subject::User(user) => member(desk, list, user),
        Subject::Team(team) => format!("团队 · {}", teams::label(desk, team)),
    }
}

fn source(desk: &Desk, list: &ScopeAccess, grant: &Grant) -> String {
    let from = member(desk, list, grant.issuer);
    let to = subject_label(desk, list, grant.subject);
    if grant.subject == Subject::User(grant.issuer)
        && grant.parent.is_none()
        && grant.rights.contains(&ScopeRight::Manage)
    {
        format!("{to} · 初始管理授权")
    } else if let Some(parent) = grant.parent {
        format!("{from} → {to} · 转授自 #{:.8}", parent.to_string())
    } else {
        format!("{from} → {to} · 直接授权")
    }
}

fn rights_label(rights: &BTreeSet<ScopeRight>) -> String {
    rights
        .iter()
        .copied()
        .map(name)
        .collect::<Vec<_>>()
        .join("、")
}

fn member(desk: &Desk, list: &ScopeAccess, id: Id) -> String {
    let short = &id.to_string()[..8];
    if desk.user_id() == id {
        return format!("我 · {short}");
    }
    list.users
        .iter()
        .find(|u| u.id == id)
        .map(|u| {
            if u.owner {
                format!("{} · {short} · 管理资格", u.name)
            } else {
                format!("{} · {short}", u.name)
            }
        })
        .unwrap_or_else(|| format!("成员 {short}"))
}

impl Workbench {
    #[cfg(all(feature = "team", target_os = "linux"))]
    pub(in crate::desk::ui) fn ordinary_summary(list: &ScopeAccess, user: Id) -> String {
        let rights = crate::desk::ui::account::ordinary_rights(list, user);
        format!("普通会话 · {}", rights_label(&rights))
    }

    pub(in crate::desk::ui::settings) fn show_grants(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .settings
            .as_ref()
            .is_some_and(|s| !s.access.grants.open)
            && !self.lost_access()
        {
            self.load_grants(false, w, cx);
        }
    }

    fn change_grants(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Grants)) {
        if let Some(s) = &mut self.settings
            && s.access.grants.pending.is_none()
        {
            change(&mut s.access.grants);
            cx.notify();
        }
    }

    fn load_grants(&mut self, submit: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.as_mut().map(|s| &mut s.access.grants) else {
            return;
        };
        if self.offline.is_some() || page.pending.is_some() {
            return;
        }
        let request = if submit {
            if !self.shown.is_owner() || !page.current(&self.shown) {
                return;
            }
            let (true, Some(base), Some(edit)) =
                (page.reviewing, page.snapshot.take(), page.edit.take())
            else {
                return;
            };
            Some((base, edit))
        } else {
            None
        };
        let token = Id::new_v4();
        let desk = self.shown.clone();
        *page = Grants {
            open: true,
            pending: Some(token),
            caller: Some(Observation::capture(&desk)),
            ..Default::default()
        };
        cx.spawn_in(w, async move |this, cx| {
            let (confirmed, result) = cx
                .background_spawn(async move {
                    let confirmed = if let Some((base, edit)) = request {
                        if let Err(e) = edit.apply(&desk, &base) {
                            return (false, Err(e));
                        }
                        true
                    } else {
                        false
                    };
                    let result = desk
                        .scope_access()
                        .map_err(|e| crate::workspace_client::message(&e))
                        .map(|list| {
                            #[cfg(all(feature = "team", target_os = "linux"))]
                            let sessions = if desk.is_owner() && desk.session_id().is_none() {
                                desk.member_sessions(&list).ok()
                            } else {
                                None
                            };
                            #[cfg(not(all(feature = "team", target_os = "linux")))]
                            let sessions = ();
                            (list, sessions)
                        });
                    (confirmed, result)
                })
                .await;
            let _ = this.update_in(cx, |app, _, cx| {
                if let Some(s) = &mut app.settings
                    && s.access.grants.pending == Some(token)
                {
                    let page = &mut s.access.grants;
                    if !page.same_caller(&app.shown) {
                        *page = Grants::default();
                        cx.notify();
                        return;
                    }
                    page.pending = None;
                    match result {
                        Ok((list, _sessions)) if list.scope == app.shown.scope => {
                            #[cfg(all(feature = "team", target_os = "linux"))]
                            {
                                page.sessions = _sessions;
                            }
                            page.snapshot = Some(list);
                            page.message = confirmed.then(|| "授权信息已更新".into());
                        }
                        Ok(_) => *page = Default::default(),
                        Err(error) => {
                            page.message = Some(if confirmed {
                                "授权信息已更新，列表读取失败。请只刷新授权列表。".into()
                            } else {
                                format!("{error}请刷新授权列表。")
                            });
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn grant_controls(&self, page: &Grants, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let owner = desk.is_owner();
        let mut panel = column().gap_2();
        if page.pending.is_some() {
            return panel.child(caption("正在核实授权…"));
        }
        let open = page.open;
        let mut header = row().child(
            control("scope-access")
                .px_0()
                .child(icon(
                    if open { Icon::Down } else { Icon::Right },
                    colors().muted,
                ))
                .child(if owner {
                    "管理本范围授权"
                } else {
                    "查看授权来源"
                })
                .on_click(cx.listener(move |app, _, w, cx| {
                    if open {
                        app.change_grants(cx, |g| *g = Default::default());
                    } else {
                        app.load_grants(false, w, cx);
                    }
                })),
        );
        if !open {
            return panel.child(header);
        }
        let stale = page.snapshot.is_some() && !page.current(desk);
        if page.edit.is_none() || stale {
            header = header.child(div().flex_1()).child(
                control("reload-grants")
                    .child("刷新")
                    .on_click(cx.listener(|app, _, w, cx| app.load_grants(false, w, cx))),
            );
        }
        panel = panel.child(header);
        if stale {
            return panel.child(caption("工作区已更新，请刷新后重新核对授权。"));
        }
        if let Some(message) = &page.message {
            panel = panel.child(caption(message.clone()));
        }
        let Some(list) = &page.snapshot else {
            return panel;
        };
        if owner && let Some(edit) = &page.edit {
            return panel.child(self.grant_review(list, edit, page, cx));
        }
        if owner {
            if page.teams_open {
                return panel.child(self.team_controls(list, page.team.as_ref(), cx));
            }
            #[cfg(all(feature = "team", target_os = "linux"))]
            if desk.session_id().is_none() {
                if let Some(review) = &page.account {
                    return panel.child(self.member_review(list, review, cx));
                }
                panel = panel.child(self.member_controls(page, list, cx));
            }
            panel = panel
                .child(
                    row()
                        .child(section("团队授权与交接"))
                        .child(div().flex_1())
                        .child(button("manage-teams", "选择团队…").on_click(cx.listener(
                            |app, _, _, cx| {
                                app.change_grants(cx, |g| {
                                    g.teams_open = true;
                                    g.message = None;
                                });
                            },
                        ))),
                )
                .child(
                    caption(if list.scope == list.cursor.root {
                        "根范围可另授管理资格。普通登录文件只使用工作权限。"
                    } else {
                        "仅授权当前范围。管理资格和管理团队名册请到根范围调整。"
                    })
                    .line_height(px(20.)),
                );
            panel = panel.child(section("个人授权"));
            if !list.users.iter().any(|u| u.id != desk.user_id()) {
                panel = panel.child(caption("还没有其他账号。创建账号后即可授权。"));
            }
            for (i, u) in list
                .users
                .iter()
                .filter(|u| u.id != desk.user_id())
                .enumerate()
            {
                let user = u.id;
                let tip = format!("{} · {user}", u.name);
                let account = row().gap_1().child(
                    div()
                        .id(("grant-member", i))
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(member(desk, list, user))
                        .tooltip(move |w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                        }),
                );
                #[cfg(all(feature = "team", target_os = "linux"))]
                let account = if desk.session_id().is_none()
                    && crate::desk::ui::account::eligible(list, user)
                {
                    account.child(
                        control(("open-as", i))
                            .child("以此成员打开…")
                            .text_color(rgb(colors().accent))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.change_grants(cx, |g| {
                                    g.account = Some(members::Review::Open(user))
                                });
                            })),
                    )
                } else {
                    account
                };
                panel = panel.child(account.child(button(("give-access", i), "授权…").on_click(
                    cx.listener(move |app, _, _, cx| {
                        app.change_grants(cx, |g| g.give(Subject::User(user)));
                    }),
                )));
            }
        }
        panel = panel.child(caption(format!("生效中的授权 · {}", list.grants.len())));
        for (i, grant) in list.grants.iter().enumerate() {
            let id = grant.id;
            let mut info = column()
                .flex_1()
                .gap_1()
                .child(source(desk, list, grant))
                .child(
                    caption(format!(
                        "#{:.8} · {}",
                        id.to_string(),
                        rights_label(&grant.rights)
                    ))
                    .line_height(px(20.)),
                );
            if let Subject::Team(team) = grant.subject {
                if let Some(members) = list.rosters.get(&team) {
                    info = info.child(teams::roster(desk, list, members.iter().copied()));
                } else if !owner {
                    info = info.child(caption("你通过该团队取得权限。仅管理者可查看名册。"));
                }
            }
            let mut item = row().child(info);
            if owner {
                item = item.child(button(("revoke-access", i), "撤销…").on_click(cx.listener(
                    move |app, _, _, cx| {
                        app.change_grants(cx, |g| {
                            g.edit = Some(Change::Revoke(id));
                            g.reviewing = true;
                            g.message = None;
                        });
                    },
                )));
            }
            panel = panel.child(item);
        }
        panel
    }

    fn grant_review(
        &self,
        list: &ScopeAccess,
        edit: &Change,
        page: &Grants,
        cx: &mut Context<Self>,
    ) -> Div {
        let reviewing = page.reviewing;
        let desk = &self.shown;
        let mut panel = column()
            .gap_2()
            .child(caption(scope_caption(desk, list.scope)));
        let label = match edit {
            Change::Give { subject, rights } => {
                panel = panel.child(format!("授权给 {}", subject_label(desk, list, *subject)));
                if let Subject::Team(id) = *subject {
                    let Some(team) = page.team.as_ref().filter(|t| t.id == id) else {
                        return panel.child(caption("请刷新并重新核对团队。"));
                    };
                    panel = panel
                        .child(teams::roster(desk, list, team.members.iter().copied()))
                        .child(caption("本次授权覆盖团队现有成员和将来加入的成员。"));
                }
                let manage = rights.contains(&ScopeRight::Manage);
                let root = list.scope == list.cursor.root;
                if manage {
                    #[cfg(target_os = "linux")]
                    {
                        panel = panel
                            .child(caption("管理资格适用于整个工作区。普通会话保持原权限。请在根范围另行签发管理票据，再用 MCB_SESSION 登录并核对身份。").line_height(px(20.)))
                            .child(caption("mcbtodo session open USER --management --out FILE"));
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        panel = panel.child(caption("管理资格适用于整个工作区。普通会话保持原权限。本机核心由当前桌面进程托管，其他进程不能凭票据直接接入。").line_height(px(20.)));
                    }
                } else {
                    panel = panel.child(caption(
                        "普通会话必须包含查看工作，可另选本范围的工作权限。",
                    ));
                }
                if reviewing {
                    panel = panel
                        .child(rights_label(rights))
                        .child(caption("保留已有的独立授权。"));
                } else {
                    for (i, right) in ScopeRight::ALL.into_iter().enumerate().skip(1) {
                        if (right == ScopeRight::Manage && !root)
                            || (manage
                                && !matches!(right, ScopeRight::Manage | ScopeRight::Delegate))
                        {
                            continue;
                        }
                        panel = panel.child(
                            row().child(name(right)).child(div().flex_1()).child(
                                Switch::new(("grant-right", i))
                                    .accessibility_label(name(right))
                                    .checked(rights.contains(&right))
                                    .on_change(cx.listener(move |app, checked: &bool, _, cx| {
                                        app.change_grants(cx, |g| {
                                            if let Some(Change::Give { rights, .. }) = &mut g.edit {
                                                select_right(rights, right, *checked, root);
                                            }
                                        });
                                    })),
                            ),
                        );
                    }
                }
                "确认授权"
            }
            Change::Revoke(id) => {
                let Some(g) = list.grants.iter().find(|g| g.id == *id) else {
                    return panel;
                };
                panel = panel
                    .child(format!("撤销授权 · {}", source(desk, list, g)))
                    .child(rights_label(&g.rights));
                if let Subject::Team(team) = g.subject
                    && let Some(members) = list.rosters.get(&team)
                {
                    panel = panel.child(teams::roster(desk, list, members.iter().copied()));
                }
                if g.rights.contains(&ScopeRight::Manage) {
                    panel = panel.child(caption(teams::MANAGEMENT_LOSS).line_height(px(20.)));
                }
                panel = panel.child(
                    caption(format!(
                        "依赖此项的 {} 条转授将一并失效。保留其他独立授权，已执行的操作无法撤回。",
                        descendant_count(list, *id)
                    ))
                    .line_height(px(20.)),
                );
                "确认撤销"
            }
            Change::Roster { team, remove, add } => {
                let Some(observed) = page.team.as_ref().filter(|t| t.id == *team) else {
                    return panel.child(caption("请刷新并重新核对团队。"));
                };
                panel = panel.child(observed.review(desk, list, *remove, *add));
                "确认变更名册"
            }
        };
        panel.child(
            row()
                .justify_end()
                .child(control("cancel-grant").child("取消").on_click(cx.listener(
                    |app, _, _, cx| {
                        app.change_grants(cx, |g| {
                            g.edit = None;
                            g.reviewing = false;
                        });
                    },
                )))
                .child(
                    primary_button(
                        if reviewing {
                            "commit-grant"
                        } else {
                            "review-grant"
                        },
                        if reviewing { label } else { "核对权限" },
                    )
                    .on_click(cx.listener(
                        move |app, event: &gpui_kit::ClickEvent, w, cx| {
                            // The review and commit controls can share a screen position.
                            if event.click_count() != 1 {
                                return;
                            }
                            if reviewing {
                                app.load_grants(true, w, cx);
                            } else {
                                app.change_grants(cx, |g| g.reviewing = true);
                            }
                        },
                    )),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::workspace::{Cursor, Grant, Subject};

    #[test]
    fn review_rejects_stale_and_mismatched_snapshots() {
        let mut desk = crate::desk::tests::desk();
        let mut page = Grants {
            caller: Some(Observation::capture(&desk)),
            snapshot: Some(ScopeAccess {
                cursor: desk.view.cursor.clone(),
                scope: desk.scope,
                users: vec![],
                grants: vec![],
                rosters: Default::default(),
            }),
            ..Default::default()
        };
        assert!(page.current(&desk));
        Arc::make_mut(&mut desk.view).cursor.seq += 1;
        assert!(!page.current(&desk));
        let mut changed = desk.view.cursor.clone();
        changed.digest.push_str("-wrong");
        page.snapshot.as_mut().unwrap().cursor = changed;
        assert!(!page.current(&desk));
        page.snapshot.as_mut().unwrap().cursor = desk.view.cursor.clone();
        desk.scope = Id::new_v4();
        assert!(!page.current(&desk));
    }

    #[test]
    fn initial_management_path_is_identified_explicitly() {
        let desk = crate::desk::tests::desk();
        let grant = Grant {
            id: Id::new_v4(),
            issuer: desk.user_id(),
            subject: Subject::User(desk.user_id()),
            scope: desk.scope,
            rights: [ScopeRight::Manage].into(),
            parent: None,
            revoked: false,
        };
        let list = ScopeAccess {
            cursor: desk.view.cursor.clone(),
            scope: desk.scope,
            users: vec![],
            grants: vec![grant.clone()],
            rosters: Default::default(),
        };
        assert!(source(&desk, &list, &grant).contains("初始管理授权"));
    }

    #[test]
    fn management_is_separate_and_root_only_even_for_a_team() {
        use ScopeRight::*;
        let mut rights = [Read, Tool].into();
        select_right(&mut rights, Manage, true, false);
        assert_eq!(rights, [Read, Tool].into());
        select_right(&mut rights, Manage, true, true);
        assert_eq!(rights, [Manage].into());
        select_right(&mut rights, Delegate, true, true);
        select_right(&mut rights, Tool, true, true);
        assert_eq!(rights, [Manage, Delegate].into());
        select_right(&mut rights, Manage, false, true);
        assert_eq!(rights, [Read].into());
        select_right(&mut rights, Read, false, true);
        assert_eq!(rights, [Read].into());
    }

    #[test]
    fn revocation_counts_only_descendants_of_the_selected_path() {
        let team = Id::new_v4();
        let alice = Id::new_v4();
        let bob = Id::new_v4();
        let scope = Id::new_v4();
        let grant = |subject, issuer, parent| Grant {
            id: Id::new_v4(),
            issuer,
            subject,
            scope,
            rights: [ScopeRight::Read, ScopeRight::Delegate].into(),
            parent,
            revoked: false,
        };
        let a = grant(Subject::Team(team), Id::new_v4(), None);
        let b = grant(Subject::User(bob), alice, Some(a.id));
        let c = grant(Subject::User(alice), bob, Some(b.id));
        let independent = grant(Subject::User(bob), Id::new_v4(), None);
        let list = ScopeAccess {
            cursor: Cursor {
                root: scope,
                epoch: Id::new_v4(),
                seq: 10,
                digest: "current".into(),
            },
            scope,
            users: vec![],
            rosters: [(team, [alice].into())].into(),
            grants: vec![c, independent.clone(), b.clone(), a.clone()],
        };
        assert_eq!(descendant_count(&list, a.id), 2);
        assert_eq!(descendant_count(&list, b.id), 1);
        assert_eq!(descendant_count(&list, independent.id), 0);
    }
}
