//! The list is an authorized snapshot, not a source of grants. Selections
//! retain account IDs across revisions; text labels are never resolved by name.
use super::*;
use mcbtodo_client::desk::ScopeMember;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Role {
    Execute,
    Review,
    Observe,
}

impl Role {
    fn title(self) -> &'static str {
        match self {
            Self::Execute => "选择执行账号",
            Self::Review => "选择复核账号",
            Self::Observe => "添加旁观账号",
        }
    }

    fn accepts(self, member: &ScopeMember) -> bool {
        match self {
            Self::Execute => member.can_execute,
            Self::Review => member.can_review,
            Self::Observe => true,
        }
    }
}

fn eligible(role: Role, id: Id, members: Option<&[ScopeMember]>) -> Result<(), &'static str> {
    let rows = members.ok_or("成员清单未同步，请稍后再核对。")?;
    let member = rows
        .iter()
        .find(|m| m.id == id)
        .ok_or("此账号在当前范围不可用，请重新选择。")?;
    if role.accepts(member) {
        return Ok(());
    }
    Err(match role {
        Role::Execute => "此账号没有执行权限，请重新选择。",
        Role::Review => "此账号没有复核权限，请重新选择。",
        Role::Observe => "此账号没有读取权限。",
    })
}

pub(super) fn validate_accounts(
    assignment: &Assignment,
    user: Id,
    members: Option<&[ScopeMember]>,
) -> Result<(), &'static str> {
    for (role, entries) in [
        (Role::Execute, assignment.executor.as_slice()),
        (Role::Review, assignment.reviewer.as_slice()),
        (Role::Observe, assignment.observers.as_slice()),
    ] {
        for actor in entries {
            if let Performer::Member(id) = actor {
                eligible(role, *id, members)?;
            }
        }
    }
    if assignment.observers.contains(&Performer::Me)
        && assignment.observers.contains(&Performer::Member(user))
    {
        return Err("当前账号已在旁观者列表中。");
    }
    Ok(())
}

impl Roles {
    pub(super) fn pick(&mut self, role: Role, w: &mut Window, cx: &mut Context<Workbench>) {
        self.picker = Some(role);
        self.query.update(cx, |s, cx| {
            s.set_value(String::new(), w, cx);
            s.focus(w, cx);
        });
    }

    fn has_observer(&self, id: Id, user: Id) -> bool {
        self.observers.contains(&Performer::Member(id))
            || (id == user && self.observers.contains(&Performer::Me))
    }

    fn select(&mut self, role: Role, id: Id, user: Id) -> Result<(), &'static str> {
        let actor = Performer::Member(id);
        match role {
            Role::Execute => self.executor = actor,
            Role::Review => self.reviewer = Some(actor),
            Role::Observe => {
                if self.has_observer(id, user) {
                    return Err("旁观者已在列表中。");
                }
                if self.observers.len() >= 16 {
                    return Err("最多可以添加 16 位旁观者。");
                }
                self.observers.push(actor);
            }
        }
        self.picker = None;
        Ok(())
    }
}

impl Workbench {
    pub(super) fn picked_member(&self, id: Id, role: Role) -> Div {
        let member = Performer::Member(id);
        let tip = self.members.full_label(&self.shown, &member);
        let mut box_ = column().gap_1().flex_none().child(
            div()
                .min_w_0()
                .id(format!("picked-{}", role.title()))
                .text_size(px(13.))
                .text_color(rgb(colors().accent))
                .truncate()
                .child(self.members.label(&self.shown, &member))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                }),
        );
        if let Err(message) = eligible(role, id, self.members.rows(&self.shown)) {
            box_ = box_.child(caption(message).text_color(rgb(colors().amber)));
        }
        box_
    }

    fn choose_member(
        &mut self,
        token: Id,
        role: Role,
        id: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        if !self.team_writable() {
            return Err("当前无法修改分工。");
        }
        let edit = self
            .team_panel
            .editor
            .as_mut()
            .filter(|edit| {
                edit.token == token
                    && Some(edit.item) == self.shown.focus
                    && edit.seen == Observation::capture(&self.shown)
            })
            .ok_or("工作区已变化，请返回分工后重新核对。")?;
        let Draft::Assign(roles) = &mut edit.draft else {
            return Err("请重新打开指派。");
        };
        if roles.picker != Some(role) {
            return Err("请选择需要修改的角色。");
        }
        eligible(role, id, self.members.rows(&self.shown))?;
        roles.select(role, id, self.shown.user_id())?;
        w.focus(&self.focus, cx);
        self.error = None;
        Ok(())
    }

    pub(super) fn member_picker(
        &self,
        roles: &Roles,
        token: Id,
        role: Role,
        cx: &mut Context<Self>,
    ) -> Div {
        let desk = &self.shown;
        let query = roles.query.read(cx).value().trim().to_lowercase();
        let mut content = column()
            .flex_none()
            .gap_2()
            .child(caption(role.title()).font_weight(FontWeight::SEMIBOLD))
            .child(field(&roles.query, "搜索当前范围账号").flex_none());
        if let Some(members) = self.members.rows(desk) {
            let mut list = column()
                .id(format!("accounts-{token}-{}", role.title()))
                .flex_none()
                .max_h(px(224.))
                .overflow_y_scroll()
                .gap_1();
            let mut found = false;
            for member in members.iter().filter(|m| {
                query.is_empty()
                    || m.name.to_lowercase().contains(&query)
                    || m.id.to_string().contains(&query)
            }) {
                let id = member.id;
                let user = Performer::Member(id);
                let tip = self.members.full_label(desk, &user);
                let selected = role == Role::Observe && roles.has_observer(id, desk.user_id());
                let enabled = role.accepts(member) && !selected;
                let badge = if selected {
                    "已添加"
                } else if !enabled {
                    "只读"
                } else if id == desk.user_id() {
                    "本人"
                } else if member.owner {
                    "管理资格"
                } else {
                    "选择"
                };
                let mut line = row()
                    .id(format!("account-{id}"))
                    .h(px(42.))
                    .flex_none()
                    .px_2()
                    .rounded_md()
                    .child(
                        column()
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .truncate()
                                    .child(member.name.clone()),
                            )
                            .child(
                                mono(id.to_string())
                                    .text_size(px(10.5))
                                    .text_color(rgb(colors().muted)),
                            ),
                    )
                    .child(caption(badge).flex_none().text_color(rgb(if enabled {
                        colors().accent
                    } else {
                        colors().muted
                    })))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                    });
                if enabled {
                    line = line
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if let Err(message) = app.choose_member(token, role, id, w, cx) {
                                app.error = Some(message.into());
                            }
                            cx.notify();
                        }));
                }
                list = list.child(line);
                found = true;
            }
            content = if found {
                content.child(list)
            } else {
                content.child(caption("未找到匹配的授权账号。"))
            };
        } else {
            content = content.child(caption("当前范围的成员清单尚未同步。"));
        }
        content.child(row().child(choice(
            token,
            "返回分工",
            false,
            |roles, _, _| roles.picker = None,
            cx,
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: Id, can_execute: bool, can_review: bool) -> ScopeMember {
        ScopeMember {
            id,
            name: "林清".into(),
            owner: false,
            can_execute,
            can_review,
        }
    }

    #[test]
    fn named_roles_require_the_exact_visible_account_and_its_right() {
        let a = Id::from_u128(11);
        let b = Id::from_u128(12);
        let user = Id::from_u128(13);
        let rows = [member(a, true, false), member(b, false, true)];
        let mut roles = Assignment {
            executor: Some(Performer::Member(a)),
            reviewer: Some(Performer::Member(b)),
            observers: vec![Performer::Member(a)],
        };
        assert!(validate_accounts(&roles, user, Some(&rows)).is_ok());
        assert!(validate_accounts(&roles, user, None).is_err());
        assert!(validate_accounts(&roles, user, Some(&rows[1..])).is_err());
        roles.executor = Some(Performer::Member(b));
        assert!(validate_accounts(&roles, user, Some(&rows)).is_err());
        roles.executor = Some(Performer::Person("林清".into()));
        roles.reviewer = Some(Performer::Member(a));
        assert!(validate_accounts(&roles, user, Some(&rows)).is_err());
        roles.reviewer = None;
        roles.observers.push(Performer::Me);
        assert!(validate_accounts(&roles, a, Some(&rows)).is_err());
    }

    #[test]
    fn owner_can_read_collected_names_without_extending_assignment_rights() {
        let mut desk = crate::desk::tests::desk();
        let mut members = team::Members::default();
        let id = Id::from_u128(44);
        members.replace(&desk, vec![], [(id, "乔安".into())].into());
        assert!(
            members
                .label(&desk, &Performer::Member(id))
                .contains("乔安")
        );
        assert!(members.rows(&desk).unwrap().is_empty());
        Arc::make_mut(&mut desk.view).cursor.seq += 1;
        assert!(
            !members
                .label(&desk, &Performer::Member(id))
                .contains("乔安")
        );
    }

    #[test]
    fn duplicate_names_are_distinct_and_stale_directories_never_supply_names() {
        let mut desk = crate::desk::tests::desk();
        let mut members = team::Members::default();
        let a = Id::from_u128(11);
        let b = Id::from_u128(12);
        members.replace(
            &desk,
            vec![member(a, true, true), member(b, false, false)],
            Default::default(),
        );
        let left = members.label(&desk, &Performer::Member(a));
        assert_ne!(left, members.label(&desk, &Performer::Member(b)));
        assert_ne!(
            left,
            members.label(&desk, &Performer::Person("林清".into()))
        );
        assert!(left.contains("林清"));
        Arc::make_mut(&mut desk.view).cursor.seq += 1;
        assert!(
            !members
                .full_label(&desk, &Performer::Member(a))
                .contains("林清")
        );
    }
}
