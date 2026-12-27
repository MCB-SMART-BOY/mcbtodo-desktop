//! Remote sessions never run local setup or write a default location. Each
//! selection keeps a private, immutable routing context for this window.
use super::*;
use mcbtodo_client::desk::RemoteLogin;

#[cfg(not(target_os = "android"))]
pub fn run_remote(
    paths: WorkspacePaths,
    login: Option<RemoteLogin>,
    timezone: Option<Tz>,
    scope: Option<Id>,
    opening: Opening,
) -> Result<()> {
    let zone = match timezone {
        Some(zone) => zone,
        None => paths.workspace_timezone()?,
    };
    crate::launch(bind_keys, move |w, cx| {
        let mut view = Remote::new(paths, zone, scope, opening, w, cx);
        if let Some(login) = login {
            view.login = Some(login);
            view.connect(w, cx);
        }
        view
    })
}

pub(crate) fn choose(cx: &mut App, failed: impl FnOnce(anyhow::Error, &mut App) + 'static) {
    let context =
        WorkspacePaths::discover().and_then(|paths| Ok((paths.workspace_timezone()?, paths)));
    let (zone, paths) = match context {
        Ok(ctx) => ctx,
        Err(e) => return failed(e, cx),
    };
    crate::windows::open(
        cx,
        move |w, cx| Remote::new(paths, zone, None, Opening::default(), w, cx),
        failed,
    )
}

struct Remote {
    paths: WorkspacePaths,
    zone: Tz,
    scope: Option<Id>,
    opening: Opening,
    focus: FocusHandle,
    login: Option<RemoteLogin>,
    busy: bool,
    error: Option<String>,
    board: Option<Entity<Workbench>>,
}

impl Remote {
    fn new(
        paths: WorkspacePaths,
        zone: Tz,
        scope: Option<Id>,
        opening: Opening,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        Self {
            paths,
            zone,
            scope,
            opening,
            focus,
            login: None,
            busy: false,
            error: None,
            board: None,
        }
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.board.is_some() {
            return;
        }
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择远程会话文件".into()),
        });
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = selection.await;
            let _ = this.update(cx, |app, cx| {
                app.busy = false;
                match result {
                    Ok(Ok(Some(files))) if !files.is_empty() => {
                        app.login = None;
                        match RemoteLogin::from_file(&files[0]) {
                            Ok(login) => app.login = Some(login),
                            Err(_) => {
                                app.error = Some("无法读取远程会话，请检查登录文件和权限。".into())
                            }
                        }
                    }
                    Ok(Ok(_)) => {}
                    _ => {
                        app.error = Some(
                            "无法选择文件。可用 mcbtodo-desktop --remote 会话文件 打开。".into(),
                        )
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn connect(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.board.is_some() {
            return;
        }
        let Some(login) = self.login.clone() else {
            self.browse(cx);
            return;
        };
        let paths = self.paths.clone();
        let (zone, opening, scope) = (self.zone, self.opening, self.scope);
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let connected = cx
                .background_spawn(async move {
                    let desk = Desk::calendar_remote(&paths, &login, zone, opening.date, scope)?;
                    #[cfg(all(feature = "team", target_os = "linux"))]
                    desk.verify_member_launch()?;
                    Ok::<_, anyhow::Error>(desk)
                })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                app.busy = false;
                match connected {
                    Ok(desk) => {
                        app.login = None;
                        app.board = Some(cx.new(|cx| Workbench::initial(desk, opening, w, cx)));
                    }
                    Err(error) => {
                        app.error = Some(match crate::workspace_client::cause(&error) {
                            Some(ClientError::Unavailable | ClientError::Timeout) => {
                                "连接或证书核验失败。请核对服务地址、可信签发者和系统时间。".into()
                            }
                            Some(
                                ClientError::Authentication
                                | ClientError::RootChanged
                                | ClientError::ContextMismatch,
                            ) => "会话、工作区或数据世代已变化，请向管理者确认新凭证。".into(),
                            _ => setup_error(&error, true),
                        })
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Remote {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(board) = &self.board {
            return board.clone().into_any_element();
        }
        w.set_window_title(if self.busy {
            "mcbtodo · 远程连接中"
        } else if self.error.is_some() {
            "mcbtodo · 远程连接失败"
        } else {
            "mcbtodo · 连接远程工作区"
        });
        let c = colors();
        let mut panel=column().w_full().max_w(px(528.)).flex_none().gap_3()
            .rounded(px(12.)).border_1().border_color(rgb(c.rule)).bg(rgb(c.panel)).p_6()
            .child(brand(true))
            .child(title("连接远程工作区").text_size(px(22.)))
            .child(caption("选择管理者通过可信渠道发给你的远程会话文件。凭证仅限本人使用，不要复制到聊天或共享目录。").line_height(px(21.)));
        if let Some(login) = &self.login {
            let (address, root, epoch, home) = login.destination();
            panel = panel.child(
                column()
                    .rounded_md()
                    .bg(rgb(c.soft))
                    .p_3()
                    .gap_1()
                    .child(title(format!("TLS  ·  {address}")))
                    .child(caption(format!("工作区　{root}")))
                    .child(caption(format!("世代　　{epoch}")))
                    .child(caption(format!("范围　　{}", self.scope.unwrap_or(home))))
                    .child(caption(format!("显示时区　{}", self.zone))),
            );
        }
        panel=panel.child(caption("工作与共享计划直接写入远端，私人会话和待核对记录留在此设备。断线时暂停操作，不会改用本地库。").line_height(px(21.)));
        if let Some(error) = &self.error {
            panel = panel.child(
                caption(error.clone())
                    .text_color(rgb(c.red))
                    .line_height(px(21.)),
            );
        }
        if self.busy {
            panel = panel.child(caption("正在核对远程连接，请稍候…"));
        } else {
            let label = match (self.login.is_some(), self.error.is_some()) {
                (false, _) => "选择远程会话文件…",
                (true, true) => "重新连接",
                (true, false) => "核对身份并打开",
            };
            panel = panel.child(
                primary_button("remote-connect", label)
                    .h(px(36.))
                    .on_click(cx.listener(|app, _, w, cx| app.connect(w, cx))),
            );
            if self.login.is_some() {
                panel = panel.child(
                    control("remote-choose")
                        .child("更换远程会话文件…")
                        .text_color(rgb(c.accent))
                        .on_click(cx.listener(|app, _, _, cx| app.browse(cx))),
                );
            }
        }
        window_content()
            .id("remote-login")
            .overflow_y_scroll()
            .track_focus(&self.focus)
            .key_context("WorkspaceSetup")
            .on_action(cx.listener(|app, _: &Continue, w, cx| app.connect(w, cx)))
            .on_action(cx.listener(|app, _: &Browse, _, cx| app.browse(cx)))
            .on_action(cx.listener(|_, _: &Quit, w, _| w.remove_window()))
            .child(
                column()
                    .w_full()
                    .flex_none()
                    .min_h(w.viewport_size().height)
                    .items_center()
                    .justify_center()
                    .p_4()
                    .child(panel),
            )
            .into_any_element()
    }
}
