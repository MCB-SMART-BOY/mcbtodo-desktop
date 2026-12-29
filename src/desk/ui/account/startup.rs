//! An optional chooser for a window already authenticated as the local owner.
//! No session, account selection, or login path is persisted here.
use super::*;
use anyhow::{Context as _, Result, bail};
use gpui_kit::component::{Disableable as _, switch::Switch as Toggle};
use mcbtodo_client::model::WorkspacePaths;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Preference {
    Missing,
    On,
    Off,
    Unreadable,
}

fn paths() -> Result<WorkspacePaths> {
    Ok(WorkspacePaths::from_home(
        std::env::home_dir().context("找不到主目录")?,
    ))
}

fn location(paths: &WorkspacePaths, root: Id) -> PathBuf {
    paths
        .state_dir()
        .join(format!("desktop-account-start-{root}.json"))
}

fn local_owner(desk: &Desk) -> bool {
    desk.is_owner() && desk.session_id().is_none()
}

impl Preference {
    pub(super) fn load(desk: &Desk) -> Self {
        if !local_owner(desk) {
            return Self::Missing;
        }
        paths()
            .and_then(|p| Self::read(&p, desk.view.cursor.root))
            .unwrap_or(Self::Unreadable)
    }

    fn read(paths: &WorkspacePaths, root: Id) -> Result<Self> {
        let file = location(paths, root);
        if !file.try_exists()? {
            return Ok(Self::Missing);
        }
        match paths.read_state_file(&file)?.as_str() {
            "true" => Ok(Self::On),
            "false" => Ok(Self::Off),
            _ => bail!("无法识别启动设置"),
        }
    }

    fn save(self, paths: &WorkspacePaths, root: Id, enabled: bool) -> Result<Self> {
        let previous = match self {
            Self::Missing => None,
            Self::Off => Some("false"),
            Self::On => Some("true"),
            Self::Unreadable => bail!("请先检查本机设置"),
        };
        let value = if enabled { "true" } else { "false" };
        paths.compare_write_state(&location(paths, root), previous, value.as_bytes())?;
        Ok(if enabled { Self::On } else { Self::Off })
    }

    fn show_chooser(self) -> bool {
        matches!(self, Self::On | Self::Unreadable)
    }
}

impl Workbench {
    pub(crate) fn needs_account_choice(desk: &Desk) -> bool {
        local_owner(desk) && Preference::load(desk).show_chooser()
    }

    /// Only called for an initial window, never to install a different identity.
    pub(crate) fn choose_startup_account(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if Self::needs_account_choice(&self.shown) {
            self.identities.starting = true;
            self.accounts(w, cx);
        }
    }

    pub(super) fn startup_toggle(&self, menu: &AccountMenu, cx: &mut Context<Self>) -> Div {
        let token = menu.token;
        let invalid = menu.startup == Preference::Unreadable;
        let toggle = Toggle::new("startup-account-toggle")
            .accessibility_label("启动时选择账号")
            .disabled(invalid)
            .checked(menu.startup.show_chooser())
            .on_change(cx.listener(move |app, enabled: &bool, _, cx| {
                let Some(menu) = app.account.as_mut().filter(|m| m.token == token && !m.busy)
                else {
                    return;
                };
                if !local_owner(&app.shown) {
                    return;
                }
                let root = app.shown.view.cursor.root;
                match paths().and_then(|p| menu.startup.save(&p, root, *enabled)) {
                    Ok(next) => menu.startup = next,
                    Err(_) => {
                        menu.startup = Preference::load(&app.shown);
                        menu.error =
                            Some("未能保存，已重新读取本机设置。请检查权限或稍后重试。".into());
                    }
                }
                cx.notify();
            }));
        let hint = if invalid {
            "启动设置无法读取。请检查本机状态目录。"
        } else {
            "仅此设备上的当前库。共用系统账号时仍需锁屏。"
        };
        column()
            .flex_none()
            .p_2()
            .gap_1()
            .child(
                row()
                    .justify_between()
                    .child("启动时选择账号")
                    .child(toggle),
            )
            .child(caption(hint).line_height(px(19.)))
    }

    fn continue_owner(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.identities.starting || self.identities.busy || !local_owner(&self.shown) {
            return;
        }
        self.account = None;
        self.identities.starting = false;
        if self.page == Page::Chat {
            self.input.update(cx, |s, cx| s.focus(w, cx));
        } else {
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn startup_back(&mut self, cx: &mut Context<Self>) {
        if let Some(menu) = self
            .account
            .as_mut()
            .filter(|m| !m.busy && m.confirm.is_some())
        {
            menu.confirm = None;
            menu.error = None;
            cx.notify();
        }
    }

    fn startup_confirmation(&self, choice: &Switch, cx: &mut Context<Self>) -> Div {
        let Some(menu) = &self.account else {
            return column();
        };
        let hint = match choice.source {
            Login::Issued(_) => "本次使用临时会话。可从账号菜单返回本机库主。",
            Login::File(_) => "使用所选文件登录。退出账号后，登录文件继续有效。",
            Login::IssueFile(_) => return caption("请返回账号列表重新选择。"),
        };
        column()
            .flex_none()
            .gap_2()
            .child(confirmed_account(&self.shown, choice, menu))
            .child(caption(hint).line_height(px(20.)))
            .child(
                row()
                    .justify_end()
                    .pt_2()
                    .child(
                        button("startup-back", "返回")
                            .on_click(cx.listener(|app, _, _, cx| app.startup_back(cx))),
                    )
                    .child(
                        primary_button("startup-enter", "登录")
                            .on_click(cx.listener(|app, _, w, cx| app.switch_account(w, cx))),
                    ),
            )
    }

    /// Render as a complete root. No workbench, shortcuts, or click-through
    /// backdrop exists while the selection is pending, even if the menu closes.
    pub(in crate::desk) fn startup_account(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        const TITLE: &str = "mcbtodo · 选择账号";
        if self.window_title != TITLE {
            w.set_window_title(TITLE);
            self.window_title = TITLE.to_owned();
        }
        let size = w.viewport_size();
        let mut panel = dialog(size.width.to_f64() as f32)
            .id("startup-accounts")
            .max_w(px(440.))
            .max_h(px((size.height.to_f64() as f32 - 32.).max(120.)))
            .overflow_y_scroll()
            .p_5()
            .gap_2()
            .child(
                row()
                    .flex_none()
                    .justify_between()
                    .child(brand(true))
                    .child(title("选择账号")),
            )
            .child(separator());
        let menu = self.account.as_ref();
        let confirm = menu.and_then(|m| m.confirm.as_ref());
        if let Some(error) = menu.and_then(|m| m.error.as_ref()) {
            panel = panel.child(
                caption(error.clone())
                    .line_height(px(20.))
                    .text_color(rgb(colors().red)),
            );
        }
        if let Some(choice) = confirm {
            panel = panel.child(self.startup_confirmation(choice, cx));
        } else {
            if !self.identities.busy && local_owner(&self.shown) {
                let name = self.shown.user_name();
                panel = panel.child(
                    control("startup-owner")
                        .h(px(60.))
                        .gap_3()
                        .justify_start()
                        .child(self.profile.avatar(self.shown.user_id(), name, 38.))
                        .child(
                            column()
                                .flex_1()
                                .child(title(self.profile.name(name).to_owned()).text_size(px(16.)))
                                .child(caption("本机库主").truncate()),
                        )
                        .child(caption("继续").text_color(rgb(colors().accent)))
                        .child(icon(Icon::Right, colors().accent))
                        .on_click(cx.listener(|app, _, w, cx| app.continue_owner(w, cx))),
                );
            }
            if let Some(menu) = menu {
                if menu.busy {
                    panel = panel.child(caption("正在核对账号与权限…").p_2());
                } else {
                    panel = panel.child(
                        control("startup-file")
                            .h(px(38.))
                            .justify_start()
                            .child(icon(Icon::Plus, colors().accent))
                            .child("使用登录文件…")
                            .on_click(cx.listener(|app, _, _, cx| app.browse_account(cx))),
                    );
                    if !menu.accounts.is_empty() {
                        panel = panel.child(separator()).child(caption("已授权成员").px_2());
                        panel = self.account_targets(menu, panel, cx);
                    }
                }
            }
            if menu.is_none_or(|m| m.error.is_some() && !m.busy) {
                panel = panel.child(
                    button("startup-refresh", "重新加载账号")
                        .on_click(cx.listener(|app, _, w, cx| app.accounts(w, cx))),
                );
            }
        }
        panel = panel.child(separator()).child(
            caption("使用同一系统账号的人可直接进入本机库主。离开时请锁屏。")
                .px_2()
                .line_height(px(20.))
                .flex_none(),
        );
        window_content()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, event: &gpui_kit::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    app.startup_back(cx);
                }
                cx.stop_propagation();
            }))
            .items_center()
            .justify_center()
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::desk::environment::new_id;

    #[test]
    fn startup_choice_is_opt_in_and_scoped_to_one_vault() -> Result<()> {
        let home = tempfile::tempdir()?;
        let paths = WorkspacePaths::from_home(home.path().to_owned());
        let (a, b) = (new_id(), new_id());
        let initial = Preference::read(&paths, a)?;
        assert!(!initial.show_chooser());
        assert!(!location(&paths, a).exists());
        initial.save(&paths, a, true)?;
        assert!(Preference::read(&paths, a)?.show_chooser());
        assert!(!Preference::read(&paths, b)?.show_chooser());
        Preference::read(&paths, a)?.save(&paths, a, false)?;
        assert!(!Preference::read(&paths, a)?.show_chooser());
        Ok(())
    }

    #[test]
    fn startup_choice_preserves_newer_and_unreadable_state() -> Result<()> {
        let home = tempfile::tempdir()?;
        let paths = WorkspacePaths::from_home(home.path().to_owned());
        let root = new_id();
        let stale = Preference::read(&paths, root)?;
        stale.save(&paths, root, true)?;
        assert!(stale.save(&paths, root, false).is_err());
        assert!(Preference::read(&paths, root)?.show_chooser());
        let file = location(&paths, root);
        paths.compare_write_state(&file, Some("true"), b"unknown")?;
        let pref = Preference::read(&paths, root).unwrap_or(Preference::Unreadable);
        assert!(pref.show_chooser());
        assert!(pref.save(&paths, root, false).is_err());
        assert_eq!(paths.read_state_file(&file)?, "unknown");
        Ok(())
    }
}
