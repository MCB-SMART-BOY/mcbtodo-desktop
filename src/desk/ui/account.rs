//! Keep the OS window. A freshly authorized workbench replaces the entire
//! view, so callbacks and input entities from the previous login cannot
//! attach to the new user's session.
mod profile;
mod startup;
use mcbtodo_client::desk::WindowOwner;
pub(in crate::desk) use profile::Profile;
use profile::fallback as avatar;

#[derive(Default)]
pub(in crate::desk) struct Identities {
    owner: Option<WindowOwner>,
    starting: bool,
    drafts: HashMap<Id, ComposerDrafts>,
    initial_chats: HashMap<InitialChat, Id>,
    busy: bool,
}
// The first empty tab is window-local. A new authenticated Desk creates a
// fresh ID for it until the user names it, sends a message or adds a tab.
#[derive(Hash, PartialEq, Eq)]
struct InitialChat {
    root: Id,
    epoch: Id,
    user: Id,
    scope: Id,
}

impl InitialChat {
    fn key(desk: &Desk) -> Self {
        Self {
            root: desk.view.cursor.root,
            epoch: desk.view.cursor.epoch,
            user: desk.user_id(),
            scope: desk.scope,
        }
    }

    fn only_blank(desk: &Desk) -> bool {
        desk.conversation_warning().is_none()
            && matches!(desk.conversations().as_slice(), [chat] if chat.updated == 0 && chat.count == 0)
    }
}

impl Identities {
    pub(in crate::desk) fn has_hidden_drafts(&self) -> bool {
        self.drafts.values().any(|drafts| !drafts.0.is_empty())
    }
    pub(in crate::desk) fn remember_blank(&mut self, desk: &Desk, text: &str) {
        let key = InitialChat::key(desk);
        if !text.is_empty() && InitialChat::only_blank(desk) {
            self.initial_chats.insert(key, desk.conversation_id());
        } else {
            self.initial_chats.remove(&key);
        }
    }

    pub(in crate::desk) fn recover_blank(&mut self, desk: &Desk, drafts: &mut ComposerDrafts) {
        let Some(old) = self.initial_chats.remove(&InitialChat::key(desk)) else {
            return;
        };
        let current = desk.conversation_id();
        if old == current
            || desk.agent_name() != "local"
            || !InitialChat::only_blank(desk)
            || drafts
                .0
                .keys()
                .filter(|(scope, _)| *scope == desk.scope)
                .count()
                != 1
        {
            return;
        }
        // Retain the original observation so commands still need rechecking.
        // Never restore attachments or a connection to an external program.
        if let Some(value) = drafts.0.remove(&(desk.scope, old)) {
            drafts.0.insert((desk.scope, current), value);
        }
    }

    pub(in crate::desk) fn starting(&self) -> bool {
        self.starting
    }
    pub(super) fn can_return(&self) -> bool {
        self.owner.is_some() && !self.busy
    }
    pub(in crate::desk) fn busy(&self) -> bool {
        self.busy
    }
}
enum Authenticated {
    File(Id, PathBuf),
    Board(Box<Desk>),
}
use super::*;
use mcbtodo_client::desk::{ScopeAccess, ScopeRight};
use std::path::PathBuf;

pub(in crate::desk) struct AccountMenu {
    token: Id,
    busy: bool,
    accounts: Vec<ScopeAccess>,
    profiles: HashMap<Id, Profile>,
    startup: startup::Preference,
    editor: Option<profile::Editor>,
    confirm: Option<Switch>,
    issued: Option<(Id, PathBuf)>,
    error: Option<String>,
}

#[derive(Clone)]
struct Switch {
    identity: (Id, String, Id),
    source: Login,
}
#[derive(Clone)]
enum Login {
    Issued(usize),
    IssueFile(usize),
    File(PathBuf),
}

fn initial(name: &str) -> String {
    name.trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "·".into())
}
// Only ordinary grants are exercised by a member window. A user may
// independently hold management rights, including Manage + Delegate.
fn ordinary_grants(
    snapshot: &ScopeAccess,
    user: Id,
) -> impl Iterator<Item = &mcbtodo_client::workspace::Grant> {
    snapshot.grants.iter().filter(move |g| {
        g.scope == snapshot.scope
            && !g.revoked
            && g.rights.contains(&ScopeRight::Read)
            && snapshot.covers_user(g, user)
    })
}

pub(super) fn eligible(snapshot: &ScopeAccess, user: Id) -> bool {
    ordinary_grants(snapshot, user).next().is_some()
}

pub(super) fn ordinary_rights(
    snapshot: &ScopeAccess,
    user: Id,
) -> std::collections::BTreeSet<ScopeRight> {
    ordinary_grants(snapshot, user)
        .flat_map(|g| g.rights.iter().copied())
        .collect()
}

// The same account can be authorized in several projects with identical
// names. The summary, the temporary switch and the durable issuance all use
// the reviewed UUIDs, even if this window cannot resolve the target's path.
fn account_scope(desk: &Desk, scope: Id) -> String {
    let path = scope_caption(desk, scope);
    if path.is_empty() {
        format!("范围 {scope}")
    } else {
        path
    }
}

fn confirmed_account(desk: &Desk, choice: &Switch, menu: &AccountMenu) -> Div {
    let profile = menu.profiles.get(&choice.identity.0);
    let (user, name, scope) = &choice.identity;
    let alias = profile.map_or(name.as_str(), |p| p.name(name));
    let mut card = column().flex_none().gap_1().child(
        row()
            .gap_2()
            .child(profile.map_or_else(|| avatar(*user, name, 36.), |p| p.avatar(*user, name, 36.)))
            .child(
                column()
                    .flex_1()
                    .child(title(alias.to_owned()).text_size(px(16.)))
                    .child(caption(format!("账号 · {name}")).line_height(px(19.))),
            ),
    );
    let path = scope_caption(desk, *scope);
    if !path.is_empty() {
        card = card.child(caption(path).line_height(px(19.)));
    }
    if let Login::Issued(index) | Login::IssueFile(index) = choice.source
        && let Some(snapshot) = menu.accounts.get(index)
    {
        card =
            card.child(caption(Workbench::ordinary_summary(snapshot, *user)).line_height(px(19.)));
    }
    card.child(caption(format!("账号 ID　{user}")).text_size(px(11.)))
        .child(caption(format!("范围 ID　{scope}")).text_size(px(11.)))
}

fn separator() -> Div {
    div()
        .flex_none()
        .h(px(1.))
        .mx_2()
        .my_1()
        .bg(rgb(colors().rule))
}

impl Workbench {
    pub(super) fn account_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let tip = format!(
            "{} · 切换账号与登录",
            self.profile.name(self.shown.user_name())
        );
        control("account-menu")
            .size(px(34.))
            .rounded_full()
            .px_0()
            .child(
                self.profile
                    .avatar(self.shown.user_id(), self.shown.user_name(), 28.),
            )
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
            })
            .on_click(cx.listener(|app, _, w, cx| app.accounts(w, cx)))
    }

    pub(super) fn rail_profile(&self) -> (Div, String) {
        let name = self.shown.user_name();
        (
            self.profile.avatar(self.shown.user_id(), name, 28.),
            self.profile.name(name).to_owned(),
        )
    }
    pub(super) fn accounts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.lost_access() || self.offline.is_some() {
            return;
        }
        self.close_chat_popovers(w);
        let desk = self.shown.clone();
        let owner = desk.is_owner() && desk.session_id().is_none();
        let token = mcbtodo_client::desk::environment::new_id();
        self.account = Some(AccountMenu {
            token,
            busy: owner,
            accounts: vec![],
            profiles: HashMap::new(),
            startup: startup::Preference::load(&desk),
            editor: None,
            confirm: None,
            issued: None,
            error: None,
        });
        w.focus(&self.focus, cx);
        cx.notify();
        if owner {
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn(async move {
                        let accounts = desk.member_accesses()?;
                        let mut profiles = HashMap::new();
                        for snapshot in &accounts {
                            for u in &snapshot.users {
                                if u.id != desk.user_id() && eligible(snapshot, u.id) {
                                    profiles
                                        .entry(u.id)
                                        .or_insert_with(|| Profile::load(&desk, u.id));
                                }
                            }
                        }
                        anyhow::Ok((accounts, profiles))
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    let Some(menu) = app.account.as_mut().filter(|m| m.token == token) else {
                        return;
                    };
                    menu.busy = false;
                    match result {
                        Ok((accounts, profiles)) => {
                            menu.accounts = accounts;
                            menu.profiles = profiles
                        }
                        Err(_) => menu.error = Some("暂时无法读取成员列表，请重新打开。".into()),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn browse_account(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.account.as_mut().filter(|m| !m.busy) else {
            return;
        };
        let request = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择本库的成员登录文件".into()),
        });
        let token = menu.token;
        menu.busy = true;
        menu.error = None;
        let desk = self.shown.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = match request.await {
                Ok(Ok(Some(paths))) if paths.len() == 1 => {
                    let path = paths[0].clone();
                    cx.background_spawn(async move {
                        desk.preview_member(&path)
                            .map(|identity| {
                                Some(Switch {
                                    identity,
                                    source: Login::File(path),
                                })
                            })
                            .map_err(|_| "请选择本库有效的普通会话登录文件。")
                    })
                    .await
                }
                Ok(Ok(_)) => Ok(None),
                _ => Err("无法打开文件选择器。请检查桌面文件服务。"),
            };
            let _ = this.update(cx, |app, cx| {
                let Some(menu) = app.account.as_mut().filter(|m| m.token == token) else {
                    return;
                };
                menu.busy = false;
                match result {
                    Ok(selection) => menu.confirm = selection,
                    Err(message) => menu.error = Some(message.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn switch_blocked(&self, cx: &App) -> Option<&'static str> {
        if self.sending
            || self.shown.confirm
            || self.checking.is_some()
            || self.queued.is_some()
            || self.shown.write_status() != WriteStatus::Ready
        {
            return Some("请先等当前操作结束并核对写入回执。");
        }
        if self.room.unsaved(cx)
            || self.form.is_some()
            || self.team_panel.editing()
            || !self.unsent.is_empty()
            || self
                .inbox_drafts
                .values()
                .any(|v| !v.read(cx).value().trim().is_empty())
            || self.chat_rename.is_some()
        {
            return Some("请先保存或取消正在编辑的工作、收件或手账。会话草稿可保留。");
        }
        None
    }

    fn install_identity(&mut self, next: Desk, w: &mut Window, cx: &mut Context<Self>) {
        let old = self.shown.user_id();
        let mut accounts = std::mem::take(&mut self.identities);
        accounts.busy = false;
        accounts.starting = false;
        if let Some(owner) = self.shown.window_owner() {
            accounts.owner = Some(owner)
        }
        if next.is_owner() {
            accounts.owner = None
        }
        let text = self.input.read(cx).value().to_string();
        accounts.remember_blank(&self.shown, &text);
        if !text.is_empty() {
            self.drafts.0.insert(
                (self.shown.scope, self.shown.conversation_id()),
                (text, self.draft.take()),
            );
        }
        accounts
            .drafts
            .insert(old, std::mem::take(&mut self.drafts));
        let mut drafts = accounts.drafts.remove(&next.user_id()).unwrap_or_default();
        accounts.recover_blank(&next, &mut drafts);
        let restore = drafts.0.remove(&(next.scope, next.conversation_id()));
        let opening = Opening {
            week: true,
            ..Default::default()
        };
        let view = cx.new(|cx| {
            let mut app = Self::new(next, opening, w, cx);
            app.drafts = drafts;
            app.identities = accounts;
            if let Some((text, context)) = restore {
                app.input
                    .update(cx, |input, cx| input.set_value(text, w, cx));
                app.draft = context;
            }
            app.notice = Some(format!("当前账号 · {}", app.shown.user_name()));
            app
        });
        w.replace_root(cx, move |w, cx| gpui_kit::base::Root::new(view, w, cx));
    }

    pub(super) fn return_owner(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.identities.busy {
            return;
        }
        let Some(owner) = self.identities.owner.clone() else {
            return;
        };
        if !self.read_denied
            && let Some(message) = self.switch_blocked(cx)
        {
            if let Some(menu) = self.account.as_mut() {
                menu.error = Some(message.into())
            }
            cx.notify();
            return;
        }
        self.identities.busy = true;
        if let Some(menu) = self.account.as_mut() {
            menu.busy = true;
        }
        let desk = self.shown.clone();
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_spawn(async move { desk.switch_owner(&owner) })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                app.identities.busy = false;
                match result {
                    Ok(next) => app.install_identity(next, w, cx),
                    Err(_) => {
                        let msg = "无法验证本机库主，请检查服务后再试。";
                        if let Some(m) = app.account.as_mut() {
                            m.busy = false;
                            m.error = Some(msg.into());
                        }
                        app.error = Some(msg.into());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn switch_account(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let blocked = self.switch_blocked(cx);
        let Some(menu) = self.account.as_mut().filter(|m| !m.busy) else {
            return;
        };
        if let Some(message) = blocked {
            menu.error = Some(message.into());
            cx.notify();
            return;
        }
        let Some(selection) = menu.confirm.take() else {
            return;
        };
        let token = menu.token;
        let snapshot = match selection.source {
            Login::Issued(i) | Login::IssueFile(i) => menu.accounts.get(i).cloned(),
            Login::File(_) => None,
        };
        menu.busy = true;
        menu.error = None;
        self.identities.busy = true;
        let desk = self.shown.clone();
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let target = selection.identity.0;
                    match selection.source {
                        Login::IssueFile(_) => desk
                            .issue_member_login_in(
                                snapshot.as_ref().expect("reviewed scope"),
                                target,
                            )
                            .map(|(id, p)| Authenticated::File(id, p)),
                        Login::Issued(_) => desk
                            .switch_member_in(snapshot.as_ref().expect("reviewed scope"), target)
                            .map(|next| Authenticated::Board(Box::new(next))),
                        Login::File(path) => desk
                            .switch_member_login(&path, &selection.identity)
                            .map(|next| Authenticated::Board(Box::new(next))),
                    }
                })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                app.identities.busy = false;
                let Some(menu) = app.account.as_mut().filter(|m| m.token == token) else {
                    return;
                };
                menu.busy = false;
                match result {
                    Ok(Authenticated::File(id, p)) => menu.issued = Some((id, p)),
                    Ok(Authenticated::Board(next)) => {
                        app.install_identity(*next, w, cx);
                        return;
                    }
                    Err(_) => {
                        menu.error = Some("未确认操作结果。请核对账号、范围授权和有效会话。".into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn account_targets(
        &self,
        menu: &AccountMenu,
        mut panel: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let desk = &self.shown;
        let mut count = 0;
        let token = menu.token;
        for (i, snapshot) in menu.accounts.iter().enumerate() {
            let project = account_scope(desk, snapshot.scope);
            for account in snapshot
                .users
                .iter()
                .filter(|u| u.id != desk.user_id() && eligible(snapshot, u.id))
            {
                let profile = menu.profiles.get(&account.id);
                let target = Switch {
                    identity: (account.id, account.name.clone(), snapshot.scope),
                    source: Login::Issued(i),
                };
                let suffix = format!("#{:.8} · {project}", account.id.to_string());
                let session = Workbench::ordinary_summary(snapshot, account.id);
                let hint = format!(
                    "{} · {}\n{project} · {}\n{session}",
                    account.name, account.id, snapshot.scope
                );
                panel = panel.child(
                    control(ElementId::named_usize("account-target", count))
                        .h(px(51.))
                        .gap_3()
                        .justify_start()
                        .child(profile.map_or_else(
                            || avatar(account.id, &account.name, 31.),
                            |p| p.avatar(account.id, &account.name, 31.),
                        ))
                        .child(
                            column()
                                .flex_1()
                                .child(
                                    div().font_weight(FontWeight::SEMIBOLD).truncate().child(
                                        profile
                                            .map_or(account.name.as_str(), |p| {
                                                p.name(&account.name)
                                            })
                                            .to_owned(),
                                    ),
                                )
                                .child(caption(suffix).truncate()),
                        )
                        .child(icon(Icon::Right, colors().muted))
                        .tooltip(move |w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(m) = app
                                .account
                                .as_mut()
                                .filter(|m| m.token == token && !m.busy && m.confirm.is_none())
                            {
                                m.confirm = Some(target.clone());
                                m.error = None;
                            }
                            cx.notify();
                        })),
                );
                count += 1;
            }
        }
        if count == 0 {
            panel = panel.child(caption("还没有获普通查看权限的其他成员。").p_2());
        }
        panel
    }

    pub(super) fn account_menu(
        &self,
        menu: &AccountMenu,
        body: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let desk = &self.shown;
        let owner = desk.is_owner() && desk.session_id().is_none();
        let user = desk.user_id();
        let mut panel = column()
            .id("accounts")
            .occlude()
            .absolute()
            .top(px(41.))
            .right(px(10.))
            .w(px(356_f32.min(width - 20.)))
            .max_h(px((height - 58.).max(152.)))
            .overflow_y_scroll()
            .p_2()
            .gap_1()
            .rounded_xl()
            .shadow(crate::components::flyout_shadow())
            .border_1()
            .border_color(rgb(colors().border))
            .bg(rgb(colors().bg))
            .child(
                row()
                    .p_2()
                    .gap_3()
                    .child(self.profile.avatar(user, desk.user_name(), 46.))
                    .child(
                        column()
                            .flex_1()
                            .child(
                                title(self.profile.name(desk.user_name()).to_owned())
                                    .text_size(px(16.))
                                    .truncate(),
                            )
                            .child(caption(format!(
                                "{} · {} · #{:.8}",
                                desk.user_name(),
                                if owner {
                                    "本机管理凭据"
                                } else if desk.is_owner() {
                                    "管理会话"
                                } else {
                                    "普通会话"
                                },
                                user.to_string()
                            ))),
                    )
                    .child(icon(Icon::Check, colors().accent)),
            )
            .child(
                caption(format!("当前范围 · {}", desk.scope_label()))
                    .px_2()
                    .whitespace_normal(),
            )
            .child(
                caption(format!(
                    "工作{} · 草案{} · 决议{}",
                    if desk.can_write_work() {
                        "可写"
                    } else {
                        "只读"
                    },
                    if desk.can_draft() {
                        "可起草"
                    } else {
                        "不可起草"
                    },
                    if desk.can_decide() {
                        "可决定"
                    } else {
                        "不可决定"
                    }
                ))
                .px_2()
                .whitespace_normal(),
            )
            .child(separator());
        if !self.profile.summary().is_empty() && menu.editor.is_none() {
            panel = panel.child(caption(self.profile.summary()).px_2().truncate());
        }
        if let Some(message) = &menu.error {
            panel = panel.child(caption(message.clone()).p_2().text_color(rgb(colors().red)));
        }
        if menu.busy {
            panel = panel.child(caption("正在核对账号与权限…").p_3());
        } else if let Some(fields) = &menu.editor {
            panel = panel.child(self.profile_editor(fields, cx));
        } else if let Some((id, path)) = &menu.issued {
            let path = path.clone();
            panel=panel
                .child(title(format!("已签发登录文件 · #{:.8}",id.to_string())).p_2())
                .child(caption("保存在本机私有目录。复制路径后，在“登录其他账号”中选择该文件。请勿上传或放进 Vault。").px_2().line_height(px(20.)))
                .child(caption("停用时请到该项目的成员管理中撤销会话。").px_2())
                .child(row().p_2().justify_end().gap_2()
                    .child(button("ticket-ready","完成").on_click(cx.listener(|app,_,_,cx|{
                        app.account=None;
                        cx.notify();
                    })))
                    .child(primary_button("copy-ticket-path","复制文件路径").on_click(cx.listener(move |app,_,_,cx|{
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(path.to_string_lossy().into_owned()));
                        app.account=None;
                        app.notice=Some("已复制登录文件路径。".into());
                        cx.notify();
                    }))));
        } else if let Some(s) = &menu.confirm {
            let (description, action) = match s.source {
                Login::Issued(_) => (
                    "在当前窗口进入该项目。可随时从头像返回本机库主，未发送的会话草稿按账号保留。",
                    "切换账号",
                ),
                Login::IssueFile(_) => (
                    "持有此文件即可使用该成员的项目权限。关闭窗口不会注销，需库主手动撤销。仅在本机私有目录保存。",
                    "确认签发",
                ),
                Login::File(_) => ("使用普通会话登录。退出账号不会撤销这份登录文件。", "登录"),
            };
            let mut actions = row().justify_end().gap_1().p_2();
            if let Login::Issued(index) = s.source {
                actions = actions.child(button("issue-ticket", "签发登录文件…").on_click(
                    cx.listener(move |app, _, _, cx| {
                        if let Some(s) = app.account.as_mut().and_then(|menu| menu.confirm.as_mut())
                        {
                            s.source = Login::IssueFile(index);
                        }
                        cx.notify();
                    }),
                ));
            }
            actions = actions
                .child(
                    button("cancel-account", "取消").on_click(cx.listener(|app, _, _, cx| {
                        if let Some(m) = app.account.as_mut() {
                            m.confirm = None;
                        }
                        cx.notify();
                    })),
                )
                .child(
                    primary_button("switch-account", action)
                        .on_click(cx.listener(|app, _, w, cx| app.switch_account(w, cx))),
                );
            panel = panel
                .child(confirmed_account(desk, s, menu).p_2())
                .child(caption(description).px_2().line_height(px(20.)))
                .child(actions);
        } else {
            panel = panel.child(
                control("profile-settings")
                    .justify_start()
                    .h(px(36.))
                    .child(icon(Icon::Edit, colors().subtle))
                    .child("个人资料与头像")
                    .on_click(cx.listener(|app, _, w, cx| app.edit_profile(w, cx))),
            );
            if owner {
                panel = panel
                    .child(self.startup_toggle(menu, cx))
                    .child(separator())
                    .child(caption("切换账号").px_2());
                panel = self.account_targets(menu, panel, cx);
                panel = panel.child(separator());
            }
            panel = if let Some(address) = desk.remote_address() {
                panel
                    .child(
                        caption(format!("远程工作区 · TLS {address}"))
                            .px_2()
                            .whitespace_normal(),
                    )
                    .child(
                        control("remote-account")
                            .justify_start()
                            .h(px(36.))
                            .child(icon(Icon::Plus, colors().accent))
                            .child("在新窗口连接远程工作区…")
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.account = None;
                                Self::open_remote(cx);
                                cx.notify();
                            })),
                    )
                    .child(caption("关闭窗口后，凭证仍由管理者维护。").px_2().pb_1())
            } else {
                panel
                    .child(
                        control("account-login")
                            .justify_start()
                            .h(px(36.))
                            .child(icon(Icon::Plus, colors().accent))
                            .child("登录其他账号…")
                            .on_click(cx.listener(|app, _, _, cx| app.browse_account(cx))),
                    )
                    .child(caption("选择本地普通会话的登录文件。").px_2().pb_1())
            };
            if desk.is_owner() {
                panel = panel.child(
                    control("account-settings")
                        .justify_start()
                        .h(px(36.))
                        .child(icon(Icon::Settings, colors().subtle))
                        .child("管理成员与权限…")
                        .on_click(cx.listener(|app, _, w, cx| {
                            app.account = None;
                            app.open_member_settings(w, cx);
                        })),
                );
            } else if self.identities.can_return() {
                panel = panel.child(separator()).child(
                    control("return-owner")
                        .justify_start()
                        .h(px(38.))
                        .child(icon(Icon::Left, colors().accent))
                        .child("返回本机库主")
                        .on_click(cx.listener(|app, _, w, cx| app.return_owner(w, cx))),
                );
            } else {
                panel = panel.child(
                    control("account-close")
                        .justify_start()
                        .h(px(36.))
                        .text_color(rgb(colors().red))
                        .child("退出当前账号窗口")
                        .on_click(cx.listener(|app, _, w, cx| {
                            app.account = None;
                            if app.can_close(w, cx) {
                                w.remove_window();
                            }
                        })),
                );
            }
        }
        window_content()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, e: &gpui_kit::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" && !app.account.as_ref().is_some_and(|m| m.busy) {
                    app.account = None;
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .child(self.header(width, cx))
            .child(body)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .id("dismiss-account")
                    .occlude()
                    .on_click(cx.listener(|app, _, _, cx| {
                        if !app.account.as_ref().is_some_and(|m| m.busy) {
                            app.account = None;
                            cx.notify();
                        }
                    })),
            )
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switching_uses_current_team_and_personal_grants_even_for_a_manager() {
        use ScopeRight::*;
        use mcbtodo_client::workspace::{Cursor, Grant, Subject, User};
        let user = Id::new_v4();
        let scope = Id::new_v4();
        let team = Id::new_v4();
        let grant = |subject, rights| Grant {
            id: Id::new_v4(),
            issuer: Id::new_v4(),
            subject,
            scope,
            rights,
            parent: None,
            revoked: false,
        };
        let mut list = ScopeAccess {
            cursor: Cursor {
                root: scope,
                epoch: Id::new_v4(),
                seq: 2,
                digest: "current".into(),
            },
            scope,
            users: vec![User {
                id: user,
                name: "Manager".into(),
                owner: true,
            }],
            grants: vec![
                grant(Subject::Team(team), [Read, Write].into()),
                grant(Subject::User(user), [Manage, Delegate].into()),
            ],
            rosters: [(team, [user].into())].into(),
        };
        assert!(eligible(&list, user));
        assert_eq!(ordinary_rights(&list, user), [Read, Write].into());
        list.rosters.clear();
        assert!(!eligible(&list, user));
        list.grants
            .push(grant(Subject::User(user), [Read, Draft].into()));
        assert_eq!(ordinary_rights(&list, user), [Read, Draft].into());
        list.grants[2].revoked = true;
        assert!(!eligible(&list, user));
        list.grants[2].revoked = false;
        list.grants[2].scope = Id::new_v4();
        assert!(!eligible(&list, user));
    }

    #[test]
    fn initial_chat_draft_survives_a_new_empty_tab_for_the_same_account_and_scope() {
        let mut accounts = Identities::default();
        let first = crate::desk::tests::desk();
        let old = (first.scope, first.conversation_id());
        let mut drafts = ComposerDrafts::default();
        accounts.remember_blank(&first, "/done");
        drafts
            .0
            .insert(old, ("/done".into(), Some(DraftContext::new(&first))));
        let mut fresh = first.independent_view();
        fresh.focus = Some(Id::from_u128(30));
        let current = (fresh.scope, fresh.conversation_id());
        assert_ne!(old, current);
        let mut other = fresh.clone();
        other.scope = Id::from_u128(42);
        accounts.recover_blank(&other, &mut drafts);
        other.scope = first.scope;
        Arc::make_mut(&mut other.view).cursor.epoch = Id::from_u128(43);
        accounts.recover_blank(&other, &mut drafts);
        assert!(drafts.0.contains_key(&old));
        accounts.recover_blank(&fresh, &mut drafts);
        assert!(!drafts.0.contains_key(&old));
        let (text, observed) = drafts.0.remove(&current).unwrap();
        assert_eq!(text, "/done");
        assert!(observed.unwrap().stale(&fresh, &ComposerInput::Text(text)));
    }

    #[test]
    fn initial_chat_recovery_never_overwrites_or_joins_an_existing_conversation() {
        let mut accounts = Identities::default();
        let first = crate::desk::tests::desk();
        let mut next = first.independent_view();
        let old = (first.scope, first.conversation_id());
        let current = (next.scope, next.conversation_id());
        let mut drafts = ComposerDrafts::default();
        drafts.0.insert(old, ("原草稿".into(), None));
        drafts.0.insert(current, ("另一个草稿".into(), None));
        accounts.remember_blank(&first, "原草稿");
        accounts.recover_blank(&next, &mut drafts);
        assert_eq!(drafts.0.remove(&current).unwrap().0, "另一个草稿");
        next.execute(DeskAction::NewChat("既有会话".into()))
            .unwrap();
        accounts.remember_blank(&first, "原草稿");
        accounts.recover_blank(&next, &mut drafts);
        assert_eq!(drafts.0.remove(&old).unwrap().0, "原草稿");
    }

    #[test]
    fn account_scope_distinguishes_namesakes_and_keeps_an_unknown_scope_id() {
        let mut desk = crate::desk::tests::desk();
        let a = Id::from_u128(21);
        let b = Id::from_u128(22);
        for id in [a, b] {
            desk.scopes.push(mcbtodo_client::model::workspace::Scope {
                id,
                home: Some(desk.scope),
                rev: 1,
                name: "同名项目".into(),
                project: None,
            });
        }
        assert_ne!(account_scope(&desk, a), account_scope(&desk, b));
        let unknown = Id::from_u128(23);
        assert!(account_scope(&desk, unknown).contains(&unknown.to_string()));
    }

    #[test]
    fn avatar_keeps_non_latin_initials() {
        assert_eq!(initial("  乔安"), "乔");
        assert_eq!(initial("owner"), "O");
        assert_eq!(initial(" "), "·");
    }
}
