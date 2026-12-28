use super::*;

fn same_rows(before: &[Resource], after: &[Resource]) -> bool {
    before.len() == after.len()
        && before.iter().zip(after).all(|(a, b)| {
            a.selection() == b.selection()
                && a.label == b.label
                && a.media == b.media
                && a.can_pin() == b.can_pin()
                && a.can_ask() == b.can_ask()
        })
}

impl Sources {
    // Take only the current screen into the background read. In particular,
    // no draft text or model response is needed to probe its authority.
    fn probe(&self, desk: std::sync::Arc<Desk>) -> impl FnOnce() -> Result<()> + use<> {
        let providers = self.providers.clone();
        let index = self.active;
        let origin = self.origin;
        let reading = self.reading.clone();
        let page = self.page;
        let rows = self.rows.clone();
        let readable = self.readable;
        let recipient = match &self.screen {
            Screen::Preview(review) => Some(review.recipient.clone()),
            _ => None,
        };
        let citing = matches!(self.screen, Screen::Confirm(_, Change::Cite { .. }));
        move || {
            check_current(&desk, &providers)?;
            let Some(identity) = origin else {
                return Ok(());
            };
            let vault = providers[index].open(&desk)?;
            ensure!(vault.identity()? == identity);
            let ops = vault.operations()?;
            if let Some(selected) = reading {
                ops.text.require()?;
                if let Some(reviewed) = recipient {
                    let turn = desk.review_for_agent(&selected.resource)?;
                    let now = Recipient::new(turn.agent_name(), turn.model(), turn.endpoint());
                    ensure!(now == reviewed && turn.text() == selected.text);
                } else if citing {
                    selected.resource.pinned(&selected.text)?;
                } else {
                    ensure!(selected.resource.read_text()? == selected.text);
                }
            } else {
                ensure!(readable == ops.text.require().is_ok());
                let current = ops.catalog.require()?.resources(page)?;
                ensure!(same_rows(&rows, &current.resources));
            }
            check_current(&desk, &providers)
        }
    }
}

impl Workbench {
    // Re-authorize only while this tab remains visible. A failed probe must
    // also invalidate the cached list, preview, draft and any pending action.
    pub(super) fn watch_source(&mut self, ticket: Id, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(10))
                    .await;
                let Ok(Some(probe)) = this.update(cx, |app, _| {
                    let state = &app.room.sources;
                    state
                        .accepts(app.source_access().as_ref(), ticket)
                        .then(|| state.probe(app.shown.clone()))
                }) else {
                    return;
                };
                let result = cx.background_spawn(async move { probe() }).await;
                if result.is_err() {
                    let _ = this.update(cx, |app, cx| {
                        if app.room.sources.request == Some(ticket) {
                            app.room
                                .sources
                                .clear("来源或授权已变化，内容已隐藏。请重新加载。");
                            cx.notify();
                        }
                    });
                    return;
                }
            }
        })
        .detach();
    }

    fn sources_ready(&self) -> bool {
        !self.sending
            && self.form.is_none()
            && self
                .source_access()
                .is_some_and(|a| Some(&a) == self.room.sources.access.as_ref())
    }

    pub(super) fn select_provider(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.sources_ready() || index >= self.room.sources.providers.len() {
            return;
        }
        let state = &mut self.room.sources;
        state.active = index;
        state.saved = false;
        self.fetch_source(Read::List(WindowPage::default()), cx);
    }

    pub(in crate::desk::ui::scopes) fn source_step(&mut self, by: isize, cx: &mut Context<Self>) {
        if !self.sources_ready() {
            return;
        }
        let Some(env) = self.room.inventory.as_ref() else {
            return;
        };
        let state = &mut self.room.sources;
        if !matches!(state.screen, Screen::List | Screen::Replace) {
            return;
        }
        let count = if state.links() {
            saved(env, self.shown.scope).count()
        } else {
            state.rows.len()
        };
        state.index = state
            .index
            .saturating_add_signed(by)
            .min(count.saturating_sub(1));
        if count > 0 {
            state.scroll.scroll_to_item(state.index);
        }
        cx.notify();
    }

    pub(in crate::desk::ui::scopes) fn dismiss_source(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = &mut self.room.sources;
        match state.screen {
            Screen::List => return false,
            Screen::Busy(_) => {
                state.clear("已停止显示本次结果，已发出的请求可能仍在处理。");
            }
            Screen::Replace
            | Screen::Confirm(..)
            | Screen::Compose(_)
            | Screen::Preview(_)
            | Screen::Answer(_)
                if state.reading.is_some() =>
            {
                state.index = 0;
                state.show(Screen::Read);
            }
            Screen::Read if !state.saved => {
                // The server may have narrowed the catalog while reading.
                let page = state.page;
                self.fetch_source(Read::List(page), cx);
            }
            _ => state.show(Screen::List),
        }
        w.focus(&self.focus, cx);
        cx.notify();
        true
    }

    pub(in crate::desk) fn preview_source_question(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = &self.room.sources;
        let Screen::Compose(field) = &state.screen else {
            return false;
        };
        if !self.sources_ready() || field.read(cx).is_composing() {
            return true;
        }
        let Some(reading) = state.reading.clone() else {
            return true;
        };
        let question = field.read(cx).value().to_string();
        if question.trim().is_empty() {
            self.room.sources.notice = Some("请先输入问题。".into());
            cx.notify();
            return true;
        }
        w.focus(&self.focus, cx);
        self.fetch_source(Read::Preview(reading, question), cx);
        true
    }

    fn choose_reference(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        let state = &self.room.sources;
        let Some(r) = saved(env, self.shown.scope).nth(state.index) else {
            return;
        };
        if key == "enter" && matches!(state.screen, Screen::List) {
            if let Some(address) = Address::from_relation(r) {
                self.fetch_source(Read::Check(address), cx);
            }
            return;
        }
        if !self.can_write() || !env.editable {
            return;
        }
        let owner = origin_name(env, r.source);
        let scope = r.home;
        let item = r.id;
        let (label, change) = match key {
            "g" if shared(env, r) => (
                format!("停止共享{owner}的引用，管理者仍可核对。"),
                Change::Local(ResourceEdit::Remove { scope, item }),
            ),
            "g" => (
                format!("与该范围中获准查看引用的成员共享{owner}的引用标识及版本指纹。"),
                Change::Local(ResourceEdit::Collect { scope, item }),
            ),
            _ if shared(env, r) => {
                self.room.sources.notice = Some("请先停止共享，再替换或解除引用。".into());
                return;
            }
            "x" => (
                format!("解除{owner}的引用。原始资料不会被删除。"),
                Change::Local(ResourceEdit::Unlink { id: item }),
            ),
            "enter" if state.can_cite() => (
                format!("替换{owner}的引用，原始资料仍保留在来源中。"),
                Change::Cite {
                    item: r.source,
                    replace: Some(item),
                },
            ),
            _ => return,
        };
        self.room.sources.show(Screen::Confirm(label, change));
    }

    // Re-read and pin only after the user confirms. Keep the original cursor
    // and refuse a different generation, representation or device route.
    fn confirm_reference(&mut self, change: Change, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.room.sources;
        let Some(access) = state.access.clone() else {
            return;
        };
        let (item, replace) = match change {
            Change::Local(edit) => {
                // Sharing and unlinking stay local even when the source is offline.
                self.room.sources = Sources::default();
                self.submit(Source::Resource(access.base, edit), w, cx);
                return;
            }
            Change::Cite { item, replace } if state.can_cite() => (item, replace),
            _ => return,
        };
        let (Some(origin), Some(reading)) = (state.origin, state.reading.take()) else {
            return;
        };
        let providers = state.providers.clone();
        let index = state.active;
        let desk = self.shown.clone();
        let ticket = Id::new_v4();
        state.request = Some(ticket);
        state.show(Screen::Busy("正在核对来源及正文…"));
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    check_current(&desk, &providers)?;
                    ensure!(providers[index].open(&desk)?.identity()? == origin);
                    let address = reading.resource.pinned(&reading.text)?;
                    ensure!(
                        address.binding.vault == origin.vault
                            && address.binding.epoch == origin.epoch
                            && address.binding.pin.is_some()
                    );
                    check_current(&desk, &providers)?;
                    Ok::<_, anyhow::Error>(ResourceEdit::Cite {
                        item,
                        address,
                        replace,
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                if !app
                    .room
                    .sources
                    .accepts(app.source_access().as_ref(), ticket)
                {
                    return;
                }
                if let Ok(edit) = result
                    && app.sources_ready()
                    && app.can_write()
                    && app
                        .room
                        .visible_env(&app.shown)
                        .is_some_and(|env| env.editable)
                {
                    app.room.sources = Sources::default();
                    app.submit(Source::Resource(access.base, edit), w, cx);
                } else {
                    app.room
                        .sources
                        .clear("来源、权限或正文已变化，未写入引用。请刷新。");
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::desk::ui::scopes) fn source_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.sources_ready() {
            return;
        }
        if key == "back" {
            self.dismiss_source(w, cx);
            return;
        }
        let state = &self.room.sources;
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        let writable = env.editable && self.can_write();
        let scope = self.shown.scope;
        match (&state.screen, key) {
            (Screen::Busy(_), _) => return,
            (Screen::List, "r") => {
                self.room.sources = Sources::default();
                self.prepare_sources(cx);
            }
            (Screen::List, "h" | "l") if !state.providers.is_empty() => {
                let count = state.providers.len();
                let index = (state.active + if key == "h" { count - 1 } else { 1 }) % count;
                self.select_provider(index, cx);
            }
            (Screen::List, "t") => {
                let state = &mut self.room.sources;
                state.saved = !state.saved;
                state.forget_page();
                state.show(Screen::List);
                if !state.saved && !state.providers.is_empty() {
                    self.fetch_source(Read::List(WindowPage::default()), cx);
                }
            }
            (Screen::List | Screen::Replace, "j" | "k") => {
                self.source_step(if key == "j" { 1 } else { -1 }, cx)
            }
            (Screen::List, "p" | "n") if !state.saved => {
                let page = if key == "p" {
                    WindowPage::new(
                        state.page.offset().saturating_sub(state.page.limit()),
                        state.page.limit(),
                    )
                    .ok()
                } else {
                    state.next
                };
                if let Some(page) = page {
                    self.fetch_source(Read::List(page), cx);
                }
            }
            (Screen::List, "x" | "g") if state.saved && writable => self.choose_reference(key, cx),
            (Screen::List | Screen::Replace, "enter") if state.links() => {
                self.choose_reference(key, cx)
            }
            (Screen::List, "enter") if state.readable => {
                if let Some(row) = state.rows.get(state.index) {
                    self.fetch_source(Read::Open(row.clone()), cx);
                }
            }
            (Screen::Read, "q")
                if state.can_ask()
                    && self.shown.agent_name() != "local"
                    && self.shown.agent_project().is_none() =>
            {
                let field =
                    cx.new(|cx| InputState::new(w, cx).placeholder("输入关于这份资料的问题"));
                field.update(cx, |s, cx| s.focus(w, cx));
                self.room.sources.show(Screen::Compose(field));
            }
            (Screen::Compose(_), "preview") => {
                self.preview_source_question(w, cx);
            }
            (Screen::Preview(preview), "send" | "f10") => {
                let Some(reading) = &state.reading else {
                    return;
                };
                let dest = Recipient::new(
                    self.shown.agent_name(),
                    self.shown.active_model(),
                    self.shown.active_endpoint(),
                );
                if !preview.matches(&dest, &reading.text) {
                    self.room.sources.clear("接收方或正文已变化，请重新核对。");
                } else {
                    self.fetch_source(Read::Ask(reading.resource.clone(), preview.clone()), cx);
                }
            }
            (Screen::Read, "e")
                if state.can_cite() && writable && saved(env, scope).next().is_some() =>
            {
                self.room.sources.index = 0;
                self.room.sources.show(Screen::Replace);
            }
            (Screen::Read, "s" | "w") if state.can_cite() && writable => {
                let item = if key == "s" {
                    scope
                } else {
                    let Some(item) = self.selected().map(|r| r.item.id).filter(|id| {
                        env.items
                            .iter()
                            .any(|r| r.id == *id && r.home == scope && !r.inbox)
                    }) else {
                        return;
                    };
                    item
                };
                self.room.sources.show(Screen::Confirm(
                    format!("关联到{}，仅写入固定版本引用。", origin_name(env, item)),
                    Change::Cite {
                        item,
                        replace: None,
                    },
                ));
            }
            (Screen::Confirm(_, change), "confirm" | "enter") if writable => {
                self.confirm_reference(change.clone(), w, cx);
            }
            _ => return,
        }
        cx.notify();
    }
}
