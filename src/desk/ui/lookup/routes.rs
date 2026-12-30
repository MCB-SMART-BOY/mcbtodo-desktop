//! Jump by identity through the normal page controllers, never by title or
//! by dispatching a search string to the command palette.
use super::*;

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Place {
    Week,
    Month,
    Work,
    Graph,
    Review,
    Chats,
    Scopes,
    Journal,
    Activity,
    MyWeek,
    #[cfg(feature = "inbox")]
    Inbox,
    #[cfg(feature = "team")]
    Center,
    #[cfg(all(target_os = "linux", feature = "vault-sources"))]
    Sources,
}

pub(super) const PAGES: &[(Place, &str, &str)] = &[
    (Place::Week, "周历", "日程 日历 本周 calendar week"),
    (Place::Month, "月历", "日程 日历 calendar month"),
    (Place::Work, "工作列表", "工作项 清单 list tasks"),
    (Place::Graph, "关系图", "前置 依赖 graph"),
    (Place::Review, "计划审阅", "草案 计划 review plan"),
    (Place::Chats, "会话", "对话 助手 chat agent"),
    (Place::Scopes, "范围目录", "项目 工作区 资料 scope project"),
    (
        Place::Journal,
        "手帐与日志",
        "手账 笔记 周记 日记 journal notes",
    ),
    (Place::Activity, "活动", "历史 activity"),
    (Place::MyWeek, "我的一周", "周回顾 weekly"),
    #[cfg(feature = "inbox")]
    (Place::Inbox, "收件箱", "待整理 inbox"),
    #[cfg(feature = "team")]
    (Place::Center, "任务中心", "执行 运行 团队 后台 runs"),
    #[cfg(all(target_os = "linux", feature = "vault-sources"))]
    (Place::Sources, "资料来源", "来源 vault sources"),
];

impl Place {
    pub(super) fn available(self, _desk: &Desk) -> bool {
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        if self == Self::Sources {
            return _desk.is_owner() && _desk.remote_address().is_none();
        }
        true
    }
    fn open(self, app: &mut Workbench, w: &mut Window, cx: &mut Context<Workbench>) {
        match self {
            Self::Chats => app.navigate(Page::Chat, w, cx),
            Self::Week => app.set_mode(Mode::Week, w, cx),
            Self::Month => app.set_mode(Mode::Month, w, cx),
            Self::Work => app.set_mode(Mode::Items, w, cx),
            Self::Graph => app.set_mode(Mode::Graph, w, cx),
            Self::Review => app.navigate(Page::Review, w, cx),
            Self::Scopes => app.open_room_tab(scopes::Tab::Directory, w, cx),
            Self::Journal => app.open_room_tab(scopes::Tab::Journal, w, cx),
            Self::Activity => app.open_activity(w, cx),
            Self::MyWeek => app.open_week(w, cx),
            #[cfg(feature = "inbox")]
            Self::Inbox => app.open_inbox(None, w, cx),
            #[cfg(feature = "team")]
            Self::Center => app.open_center(w, cx),
            #[cfg(all(target_os = "linux", feature = "vault-sources"))]
            Self::Sources => app.open_room_tab(scopes::Tab::Sources, w, cx),
        }
    }
}

pub(in crate::desk) struct LookupJump {
    passage: Option<Passage>,
    seen: Observation,
    scope: Id,
    target: Target,
    inventory: Box<Environment>,
}

impl Target {
    pub(super) fn destination(
        self,
        desk: &Desk,
        env: &Environment,
        passage: Option<Passage>,
    ) -> Option<Id> {
        let here = desk.scope;
        let scope = match self {
            Self::Work(id) => {
                let item = env.items.iter().find(|i| i.id == id && !i.inbox)?;
                if desk.view.rows.iter().any(|r| r.item.id == id) {
                    here
                } else {
                    item.home
                }
            }
            #[cfg(feature = "inbox")]
            Self::Inbox(id) => {
                let item = env.items.iter().find(|i| i.id == id && i.inbox)?;
                if agenda::inbox_indices(env, here)
                    .iter()
                    .any(|&idx| env.items[idx].id == id)
                {
                    here
                } else {
                    item.home
                }
            }
            Self::Resource(id) => {
                // Reject stale line targets before changing the active scope.
                let doc = env
                    .resources
                    .iter()
                    .find(|d| d.id == id && passage.is_none_or(|p| p.revision == d.revision))?;
                if mcbtodo_client::desk::environment::visible_documents(env, here).contains(&id) {
                    here
                } else {
                    doc.home
                }
            }
            Self::Scope(id) | Self::Chat(id, _) | Self::Plan(id, _) => id,
            #[cfg(feature = "team")]
            Self::Run { home, item, run } => {
                env.items.iter().find(|i| {
                    i.home == home && i.id == item && i.execution.runs.iter().any(|r| r.id == run)
                })?;
                if desk.view.rows.iter().any(|r| r.item.id == item) {
                    here
                } else {
                    home
                }
            }
            Self::Setting(_) | Self::Page(_) => here,
        };
        env.scopes.iter().any(|s| s.id == scope).then_some(scope)
    }
}

impl Workbench {
    pub(super) fn check_destination(
        &mut self,
        target: Target,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let blocked = self.shown.confirm || !self.enabled(Task::Find);
        let Some(p) = self.lookup.as_mut() else {
            return;
        };
        if blocked {
            p.warning = Some("请先结束当前编辑或确认。");
            cx.notify();
            return;
        }
        let passage = p
            .hits
            .iter()
            .find(|h| h.target == target)
            .and_then(|h| h.passage);
        let input = p.input.clone();
        let generation = p.generation;
        let desk = self.shown.clone();
        p.pending = true;
        p.worker = Some(cx.spawn_in(w, async move |this, cx| {
            let checked = cx
                .background_spawn(async move {
                    let env = desk.environment().ok()?;
                    let scope = target.destination(&desk, &env, passage)?;
                    Some(LookupJump {
                        passage,
                        seen: Observation::capture(&desk),
                        scope,
                        target,
                        inventory: Box::new(env),
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                let Some(p) = app
                    .lookup
                    .as_mut()
                    .filter(|p| p.input == input && p.generation == generation)
                else {
                    return;
                };
                p.pending = false;
                if p.input.read(cx).is_composing() || p.query != p.input.read(cx).value().as_ref() {
                    return;
                }
                let Some(jump) = checked.filter(|j| {
                    j.seen == p.seen
                        && p.seen == Observation::capture(&app.shown)
                        && !app.read_denied
                        && app.offline.is_none()
                        && !app.shown.confirm
                }) else {
                    p.invalidate();
                    cx.notify();
                    return;
                };
                app.close_lookup(w, cx);
                if !matches!(target, Target::Setting(_)) && !app.begin_shell_navigation(w, cx) {
                    return;
                }
                if jump.scope == app.shown.scope {
                    app.open_destination(jump, w, cx);
                    return;
                }
                if app
                    .unsent
                    .get(&jump.scope)
                    .is_some_and(|draft| draft.form.is_some())
                {
                    app.error = Some("目标范围有未保存的表单，请先从范围页继续编辑。".into());
                    cx.notify();
                    return;
                }
                let scope = jump.scope;
                app.choose_scope(scope, Page::Board, w, cx);
                // A rejected command must never become a deferred jump on a later switch.
                if app.sending {
                    app.lookup_jump = Some(jump);
                }
            });
        }));
        cx.notify();
    }

    pub(in crate::desk) fn finish_lookup_jump(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.queued.is_some() {
            return;
        }
        if let Some(jump) = self.lookup_jump.take() {
            self.open_destination(jump, w, cx);
        }
    }

    fn open_destination(&mut self, jump: LookupJump, w: &mut Window, cx: &mut Context<Self>) {
        let LookupJump {
            passage,
            scope,
            seen,
            target,
            inventory,
        } = jump;
        let current = scope == self.shown.scope
            && seen.same_identity(&self.shown)
            && inventory.cursor == self.shown.view.cursor
            && !self.read_denied
            && self.offline.is_none()
            && !self.shown.confirm
            && self.lookup.is_none();
        if !current {
            self.error
                .get_or_insert_with(|| "目标范围、记录或权限已变化，请重新查找。".into());
            cx.notify();
            return;
        }
        if self.room.visible_env(&self.shown).is_none() {
            // A scope can restore a different pinned date. The inventory's
            // 'today' flags belong to the day it was read for.
            if inventory.date != self.shown.view.date && target.needs_inventory() {
                self.reload_lookup_target(target, passage, w, cx);
                return;
            }
            self.room.accept_inventory(&self.shown, *inventory);
        }
        match target {
            Target::Work(id)
                if self
                    .shown
                    .view
                    .rows
                    .iter()
                    .any(|r| r.item.id == id && !r.item.inbox) =>
            {
                self.inspect_visible_work(id, w, cx)
            }
            Target::Resource(id) if self.resource_titles().iter().any(|r| r.0 == id) => {
                if let Some(at) = passage {
                    self.open_resource_at_line(id, at.revision, at.line, w, cx);
                } else {
                    self.open_resource(id, w, cx);
                }
            }
            Target::Plan(_, id) if self.shown.plans.iter().any(|p| p.id == id) => {
                self.open_plan(id, w, cx)
            }
            Target::Scope(_) => self.open_room_tab(scopes::Tab::Directory, w, cx),
            Target::Chat(_, id) if self.shown.conversations().iter().any(|c| c.id == id) => {
                self.navigate(Page::Chat, w, cx);
                if self.page == Page::Chat {
                    self.select_conversation(scope, id, w, cx);
                }
            }
            Target::Page(page) if page.available(&self.shown) => page.open(self, w, cx),
            Target::Setting(key) => {
                if !self.visit_setting(key, w, cx) {
                    self.error = Some("设置项已不可用。".into());
                }
            }
            #[cfg(feature = "inbox")]
            Target::Inbox(id) => self.open_inbox(Some(id), w, cx),
            #[cfg(feature = "team")]
            Target::Run { home, item, run } => self.open_run(home, item, run, w, cx),
            _ => self.error = Some("原对象已不可见，请重新查找。".into()),
        }
        cx.notify();
    }

    fn reload_lookup_target(
        &mut self,
        target: Target,
        passage: Option<Passage>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let desk = self.shown.clone();
        let seen = Observation::capture(&desk);
        cx.spawn_in(w, async move |this, cx| {
            let result = cx.background_spawn(async move { desk.environment() }).await;
            let _ = this.update_in(cx, |app, w, cx| {
                if seen != Observation::capture(&app.shown)
                    || app.lookup.is_some()
                    || app.sending
                    || app.form.is_some()
                    || app.room.editing()
                    || app.page != Page::Board
                {
                    return;
                }
                match result {
                    Ok(env) => app.open_destination(
                        LookupJump {
                            passage,
                            seen,
                            scope: app.shown.scope,
                            target,
                            inventory: Box::new(env),
                        },
                        w,
                        cx,
                    ),
                    Err(_) => {
                        app.error = Some("无法核对目标日期和资料，请刷新后查找。".into());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

impl Target {
    fn needs_inventory(self) -> bool {
        match self {
            Self::Resource(_) => true,
            #[cfg(feature = "inbox")]
            Self::Inbox(_) => true,
            _ => false,
        }
    }
}
