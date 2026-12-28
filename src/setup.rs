//! Resolve a workspace before starting anything. Never turn a read failure
//! into permission to create an empty workspace or replace a live owner.
use crate::{
    Opening,
    components::*,
    desk::{self, Workbench},
    icons::{Icon, icon},
};
use anyhow::Result;
use chrono_tz::Tz;
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, PathPromptOptions, Render,
    StatefulInteractiveElement as _, Styled as _, Window, actions,
    component::{
        IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu as _, PopupMenuItem},
    },
    div, px, rgb,
};
use mcbtodo_client::{
    ClientError,
    desk::{
        Desk,
        workspace::{Kind, SetupIssue, Target},
    },
    host::workspace_id,
    model::{Id, WorkspacePaths},
};
use std::path::Path;
#[cfg(any(not(target_os = "android"), test))]
use std::path::PathBuf;

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
mod migration;
pub(crate) mod remote;

actions!(onboarding, [Continue, Browse, Quit]);

const CAN_MIGRATE: bool = cfg!(any(target_os = "linux", target_os = "macos", windows));
const LINUX: bool = cfg!(target_os = "linux");

pub fn setup_error(error: &anyhow::Error, member: bool) -> String {
    let issue = SetupIssue::classify(error);
    let cause = crate::workspace_client::cause(error);
    let client = match issue {
        Some(SetupIssue::Incompatible) if cause == Some(ClientError::UpgradeRequired) => cause,
        Some(SetupIssue::Incompatible) => Some(ClientError::Incompatible),
        None if error.chain().any(|cause| {
            cause
                .downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::NotConnected)
        }) =>
        {
            Some(ClientError::Unavailable)
        }
        _ => cause,
    };
    // A failed member login has no right to owner paths, raw daemon output
    // or the account inventory. The original credentials stay untouched.
    if member {
        return match client {
            Some(ClientError::PermissionDenied) => {
                "此登录没有当前范围的读取权限，请联系管理者核对授权。"
            }
            Some(ClientError::Unavailable | ClientError::Timeout) => {
                "暂时无法连接工作区，请联系管理者检查服务后重试。"
            }
            Some(ClientError::UpgradeRequired) => "工作区需要升级，请联系管理者处理。",
            Some(ClientError::Incompatible) => "当前核心与桌面版本不兼容，请联系管理者检查安装。",
            _ => "成员登录未通过核对，请联系管理者检查登录文件、工作区和授权。",
        }
        .into();
    }
    match issue {
        Some(SetupIssue::PreparationUnconfirmed) => return "准备结果未知。请保留原目录和新位置，先核对目标目录，勿重复创建或恢复。".into(),
        Some(SetupIssue::MissingCore) => return "找不到核心程序。请核对配套安装和 MCB_RUNTIME_DIR。".into(),
        Some(SetupIssue::CorePermission) => return "无法访问核心程序。请检查安装目录和执行权限。".into(),
        Some(SetupIssue::UnitRead) => return "无法读取后台服务配置。已保留原配置。请检查文件和目录的读取权限，再用 mcbtodo doctor 核对。".into(),
        Some(SetupIssue::UnitMismatch) => return "后台服务配置与当前安装不一致。已保留原配置。请用 mcbtodo doctor 核对服务来源、启动命令与路径。".into(),
        _ => {}
    }
    match client {
        Some(ClientError::Authentication | ClientError::PermissionDenied) => {
            return "登录或授权核对失败。请检查工作区和登录身份。".into();
        }
        Some(ClientError::UpgradeRequired) => {
            return "工作区格式需要升级。请保留原库，在启动页选择原目录，核对转换副本后再切换。"
                .into();
        }
        Some(ClientError::Incompatible) => {
            return format!(
                "工作区协议或能力不匹配。当前桌面需要 IPC {} 和 {}，请核对正在运行的核心。",
                mcbtodo_client::WORKSPACE_IPC,
                mcbtodo_client::WORKSPACE_CONTRACT
            );
        }
        Some(ClientError::Unavailable | ClientError::Timeout) => {
            return "无法连接到工作区服务，请核对服务状态并重试。".into();
        }
        _ => {}
    }
    match issue {
        Some(SetupIssue::OwnerBusy) if !LINUX => "请关闭使用此工作区的其他进程，等核心退出后重试。".into(),
        Some(SetupIssue::MissingCredential) if !LINUX => "未能取得工作区凭据，请检查安装来源和工作区位置。".into(),
        Some(SetupIssue::MissingCredential) => "已连接到后台服务，但缺少工作区凭据。请用 mcbtodo doctor 核对安装来源。AUR 的服务应运行 /usr/bin/mcbtodo serve。".into(),
        Some(SetupIssue::RootChanged) if !LINUX => "工作区或数据版本已变化，请关闭使用旧版本的窗口，重新选择目录。".into(),
        Some(SetupIssue::RootChanged) => "后台服务的工作区或数据版本已变化。请用 mcbtodo doctor 确认服务正在使用的目录，再重新打开目标工作区。".into(),
        Some(SetupIssue::SourceUnavailable) => "无法读取旧库的数据库或配套 WAL。请保留现场，从同一次备份找回整份原库后重试。".into(),
        Some(SetupIssue::OwnerBusy) => "请先退出使用原库的客户端。用 mcbtodo doctor 确认服务来源。若由用户服务管理，请运行 systemctl --user stop mcbtodo-daemon.service 后重试。".into(),
        Some(SetupIssue::DestinationExists) => "核对过的目标位置已被占用。请点「选择…」重新选择原目录，核对新的空闲位置后再继续。".into(),
        _ => "无法核对工作区。请保留原目录，检查位置、权限和配套版本。".into(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    Start,
    Member,
    Separate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Connect,
    Prepare,
    Check,
    Browse,
}

fn next_step(kind: Kind, purpose: Purpose, can_migrate: bool) -> Next {
    match (kind, purpose) {
        (Kind::Current, _) => Next::Connect,
        (_, Purpose::Member) | (Kind::Unavailable, _) => Next::Check,
        (_, Purpose::Separate) | (Kind::Other, _) => Next::Browse,
        (Kind::Upgrade | Kind::Backup, _) if can_migrate => Next::Prepare,
        (Kind::Upgrade | Kind::Backup, _) => Next::Browse,
        _ => Next::Connect,
    }
}

fn phase(kind: Kind) -> &'static str {
    match kind {
        Kind::Empty => "创建工作区",
        Kind::Backup => "核对并恢复备份",
        Kind::Upgrade => "备份、转换并核对旧工作区",
        Kind::Current => "连接服务与验证身份",
        Kind::Unavailable | Kind::Other => "检查目录",
    }
}

pub(crate) fn bind_keys(cx: &mut App) {
    desk::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("enter", Continue, Some("WorkspaceSetup")),
        KeyBinding::new("ctrl-o", Browse, Some("WorkspaceSetup")),
        KeyBinding::new("ctrl-w", Quit, Some("WorkspaceSetup")),
        KeyBinding::new("ctrl-q", Quit, Some("WorkspaceSetup")),
    ]);
}

#[cfg(not(target_os = "android"))]
pub fn run_setup(
    paths: WorkspacePaths,
    requested: Option<PathBuf>,
    choose: bool,
    opening: Opening,
    timezone: Option<Tz>,
) -> Result<()> {
    crate::launch(bind_keys, move |window, cx| {
        let purpose = if std::env::var_os("MCB_SESSION").is_some() {
            Purpose::Member
        } else {
            Purpose::Start
        };
        let mut setup = Setup::new(paths, opening, timezone, purpose, window, cx);
        setup.choose(requested.as_deref());
        if setup.target.kind == Kind::Current && !choose {
            setup.open(window, cx);
        }
        setup
    })
}

pub(crate) fn choose_window(cx: &mut App, failed: impl FnOnce(anyhow::Error, &mut App) + 'static) {
    if std::env::var_os("MCB_SESSION").is_some() {
        failed(anyhow::anyhow!("请由本机管理员打开其他工作区。"), cx);
        return;
    }
    let paths = match WorkspacePaths::discover() {
        Ok(paths) => paths,
        Err(error) => return failed(error, cx),
    };
    crate::windows::open(
        cx,
        move |window, cx| {
            Setup::new(
                paths,
                Opening::default(),
                None,
                Purpose::Separate,
                window,
                cx,
            )
        },
        failed,
    )
}

struct Setup {
    paths: WorkspacePaths,
    opening: Opening,
    purpose: Purpose,
    zone: Entity<InputState>,
    target: Target,
    root_id: Option<Id>,
    published: Option<Kind>,
    recheck: bool,
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    migration: Option<migration::Wizard>,
    focus: FocusHandle,
    error: Option<String>,
    busy: Option<&'static str>,
    board: Option<Entity<Workbench>>,
}

fn checked_zone(text: &str) -> Result<Tz> {
    text.trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("请输入有效的时区，例如 Asia/Shanghai 或 UTC。"))
}

fn unavailable(path: Option<&Path>) -> Target {
    Target {
        root: path.unwrap_or(Path::new("")).to_owned(),
        kind: Kind::Unavailable,
        preserved: None,
    }
}

fn inspect_root(target: &Target) -> Result<Option<Id>> {
    if target.kind == Kind::Current {
        Ok(Some(workspace_id(&target.root)?))
    } else {
        Ok(None)
    }
}

fn connect(
    target: Target,
    paths: &WorkspacePaths,
    purpose: Purpose,
    expected: Option<Id>,
    zone: Tz,
    opening: Opening,
) -> (Target, Result<Desk>) {
    if next_step(target.kind, purpose, CAN_MIGRATE) != Next::Connect {
        return (target, Err(anyhow::anyhow!("请重新选择可用工作区。")));
    }
    if target.kind == Kind::Current {
        match inspect_root(&target) {
            Err(error) => return (target, Err(error)),
            Ok(actual) if expected.is_none() || actual != expected => {
                return (target, Err(ClientError::RootChanged.into()));
            }
            _ => {}
        }
    }
    // Target::connect remembers the owner's selection on this machine.
    // A second window must not create, restore or select a new default.
    let (ready, result) = if purpose != Purpose::Start {
        let result = Desk::calendar(paths, target.root.clone(), zone, opening.date, None);
        (target, result)
    } else {
        target.connect(paths, Some(zone), opening.date, "我的工作")
    };
    let result = result.and_then(|desk| {
        anyhow::ensure!(
            expected.is_none_or(|root| root == desk.view.cursor.root),
            ClientError::RootChanged
        );
        anyhow::ensure!(
            purpose != Purpose::Member || desk.session_id().is_some(),
            ClientError::Authentication
        );
        anyhow::ensure!(
            purpose != Purpose::Separate || (desk.is_owner() && desk.session_id().is_none()),
            ClientError::PermissionDenied
        );
        #[cfg(all(feature = "team", target_os = "linux"))]
        desk.verify_member_launch()?;
        Ok(desk)
    });
    (ready, result)
}

impl Setup {
    fn new(
        paths: WorkspacePaths,
        opening: Opening,
        timezone: Option<Tz>,
        purpose: Purpose,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let zone = cx.new(|cx| InputState::new(w, cx).placeholder("Asia/Shanghai"));
        let initial = timezone
            .or_else(|| paths.workspace_timezone().ok())
            .map(|z| z.to_string())
            .unwrap_or_default();
        zone.update(cx, |s, cx| s.set_value(initial, w, cx));
        cx.subscribe_in(&zone, w, |app: &mut Self, _, e: &InputEvent, w, cx| {
            if matches!(e, InputEvent::PressEnter { .. }) {
                app.open(w, cx);
            }
        })
        .detach();
        w.focus(&focus, cx);
        Self {
            paths,
            opening,
            zone,
            purpose,
            target: unavailable(None),
            root_id: None,
            published: None,
            recheck: false,
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            migration: None,
            focus,
            error: None,
            busy: None,
            board: None,
        }
    }

    fn waiting_for_path(&self) -> bool {
        self.purpose == Purpose::Separate && self.target.root.as_os_str().is_empty()
    }

    fn choose(&mut self, path: Option<&Path>) {
        self.recheck = false;
        self.published = None;
        self.root_id = None;
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        {
            self.migration = None;
        }
        match Target::discover(&self.paths, path).and_then(|t| {
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            if next_step(t.kind, self.purpose, CAN_MIGRATE) == Next::Prepare {
                self.migration = Some(migration::Wizard::plan(&t, &self.paths)?);
            }
            Ok((inspect_root(&t)?, t))
        }) {
            Ok((root, target)) => {
                self.root_id = root;
                self.target = target;
                self.error = None;
            }
            Err(e) => {
                self.target = unavailable(path);
                self.error = Some(setup_error(&e, self.purpose == Purpose::Member));
            }
        }
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.purpose == Purpose::Member || self.board.is_some() {
            return;
        }
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                if self.purpose == Purpose::Separate {
                    "选择已有工作区"
                } else if CAN_MIGRATE {
                    "选择工作区、空目录或备份"
                } else {
                    "选择工作区或空目录"
                }
                .into(),
            ),
        });
        self.busy = Some("等待选择目录");
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = dialog.await;
            let _ = this.update(cx, |app, cx| {
                app.busy = None;
                match result {
                    Ok(Ok(Some(choices))) if !choices.is_empty() => app.choose(Some(&choices[0])),
                    Ok(Ok(_)) => {}
                    _ => {
                        app.error = Some(
                            "无法打开文件选择器。可运行 mcbtodo-desktop --choose --vault 目录"
                                .into(),
                        )
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn step(&self) -> Next {
        if self.recheck {
            Next::Check
        } else {
            next_step(self.target.kind, self.purpose, CAN_MIGRATE)
        }
    }

    fn report_error(&mut self, error: &anyhow::Error) {
        let reason = setup_error(error, self.purpose == Purpose::Member);
        self.recheck = SetupIssue::classify(error) == Some(SetupIssue::PreparationUnconfirmed);
        self.error = Some(if self.recheck {
            reason
        } else if matches!(self.target.kind, Kind::Upgrade | Kind::Backup) {
            format!(
                "{}失败。{reason} 未切换默认工作区。",
                phase(self.target.kind)
            )
        } else {
            format!("{}失败。{reason}", phase(self.target.kind))
        });
    }

    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.board.is_some() {
            return;
        }
        let purpose = self.purpose;
        let step = self.step();
        if self.waiting_for_path() || step == Next::Browse {
            self.browse(cx);
            return;
        }
        if step == Next::Check {
            let root = self.target.root.clone();
            self.choose((!root.as_os_str().is_empty()).then_some(root.as_path()));
            cx.notify();
            return;
        }
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        if step == Next::Prepare {
            self.prepare_copy(window, cx);
            return;
        }
        let timezone = match checked_zone(&self.zone.read(cx).value()) {
            Ok(zone) => zone,
            Err(error) => {
                self.error = Some(if purpose == Purpose::Member {
                    "无法读取本机时区，请联系管理者检查显示设置。".into()
                } else {
                    error.to_string()
                });
                cx.notify();
                return;
            }
        };
        let target = self.target.clone();
        let previous = target.kind;
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let prepared = self.migration.as_ref().and_then(|m| m.ready.clone());
        let paths = self.paths.clone();
        let opening = self.opening;
        let root = self.root_id;
        self.busy = Some(phase(previous));
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            // Retain the published target even if the subsequent service launch
            // fails. Retrying must never repeat an import or initialize again.
            let (ready, result) = cx
                .background_spawn(async move {
                    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                    if let Some(prepared) = prepared {
                        return (target, prepared.connect(&paths, timezone, opening.date));
                    }
                    connect(target, &paths, purpose, root, timezone, opening)
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.busy = None;
                if ready.kind == Kind::Current && previous != Kind::Current {
                    app.published = Some(previous);
                    app.root_id = inspect_root(&ready).ok().flatten();
                }
                app.target = ready;
                match result {
                    Ok(desk) => {
                        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
                        {
                            app.migration = None;
                        }
                        app.board = Some(cx.new(|cx| Workbench::initial(desk, opening, window, cx)))
                    }
                    Err(e) => app.report_error(&e),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

// Local, member and TLS entry share one frame. The caller owns identity
// checks, status text, and which actions are available in each state.
fn setup_panel(
    compact: bool,
    kind: &'static str,
    heading: &'static str,
    copy: &'static str,
) -> gpui_kit::Div {
    let c = colors();
    column()
        .w_full()
        .max_w(px(506.))
        .flex_none()
        .bg(rgb(c.panel))
        .rounded(px(10.))
        .border_1()
        .border_color(rgb(c.border))
        .px(px(if compact { 22. } else { 41. }))
        .py(px(if compact { 21. } else { 34. }))
        .gap(px(if compact { 10. } else { 16. }))
        .child(
            caption(kind)
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(c.accent)),
        )
        .child(
            title(heading)
                .text_size(px(if compact { 22. } else { 26. }))
                .whitespace_normal(),
        )
        .child(
            div()
                .text_size(px(14.))
                .text_color(rgb(c.subtle))
                .child(copy),
        )
}

fn setup_window(
    id: &'static str,
    window: &Window,
    focus: &FocusHandle,
    compact: bool,
    panel: gpui_kit::Div,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    window_content()
        .id(id)
        .overflow_y_scroll()
        .key_context("WorkspaceSetup")
        .track_focus(focus)
        .child(
            row()
                .px(px(if compact { 16. } else { 24. }))
                .flex_none()
                .h(px(HEADER_HEIGHT))
                .child(brand(true))
                .child(div().flex_1())
                .child(caption(format!(
                    "桌面 {}  ·  IPC {}",
                    env!("CARGO_PKG_VERSION"),
                    mcbtodo_client::WORKSPACE_IPC
                ))),
        )
        .child(
            column()
                .flex_none()
                .min_h(px((f32::from(window.viewport_size().height)
                    - HEADER_HEIGHT)
                    .max(0.)))
                .items_center()
                .justify_center()
                .p_4()
                .pb(px(if compact { 16. } else { HEADER_HEIGHT + 16. }))
                .child(panel),
        )
        .on_action(|_: &Quit, w, _| w.remove_window())
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(board) = &self.board {
            return board.clone().into_any_element();
        }
        let kind = self.target.kind;
        let reviewing = matches!(self.published, Some(Kind::Upgrade | Kind::Backup));
        let member = self.purpose == Purpose::Member;
        let owner = !member;
        let separate = self.purpose == Purpose::Separate;
        let step = self.step();
        let (heading, copy, action) = if member {
            if kind == Kind::Current {
                (
                    "核对成员登录",
                    "将以指定的成员身份连接，仅打开已获授权的范围。",
                    "连接工作区",
                )
            } else {
                (
                    "成员工作区不可用",
                    "请联系管理者检查登录文件、工作区和授权。此窗口只能重新检查原工作区。",
                    "重新检查",
                )
            }
        } else if self.recheck {
            (
                "核对准备结果",
                "下一步只检查目录。确认目标位置和工作区状态后，再决定是否继续。",
                "重新检查",
            )
        } else if self.waiting_for_path() {
            (
                "打开其他工作区",
                "在独立窗口检查并打开已有工作区。原窗口和默认工作区保持不变。",
                "选择工作区…",
            )
        } else if separate && step == Next::Browse {
            (
                "请选择已建工作区",
                "此窗口仅可连接当前格式的工作区。新建、升级或恢复请从独立启动入口操作。",
                "选择其他目录…",
            )
        } else if !CAN_MIGRATE && matches!(kind, Kind::Backup | Kind::Upgrade) {
            (
                "此设备不能转换或恢复",
                "请使用桌面客户端核对旧库或备份并转换到新目录。",
                "选择其他目录…",
            )
        } else {
            match kind {
                Kind::Empty => (
                    "欢迎使用 mcbtodo",
                    "创建「我的工作」，或继续使用已有的资料。",
                    "创建本地工作区",
                ),
                Kind::Current if reviewing => (
                    "核对新工作区",
                    "原目录和默认选择均已保留。确认后将切换到新目录，取消会保留已生成的副本。",
                    "切换并打开",
                ),
                Kind::Current if self.published.is_some() => (
                    "工作区已就绪",
                    "已生成新目录。下一步只重试连接，不会再次创建、转换或恢复。",
                    "重试连接",
                ),
                Kind::Current => (
                    "打开工作区",
                    "连接后将核对工作区标识、数据版本和登录身份。",
                    "打开工作区",
                ),
                Kind::Upgrade => (
                    "升级已有工作区",
                    "将原库、数据库日志和工作文件备份到独立目录，从副本转换并核验。核对结果后再决定是否切换。",
                    "备份并转换",
                ),
                Kind::Backup => (
                    "从备份恢复",
                    "先验证备份，再恢复到新目录。原备份保留，核对结果后再决定是否切换。",
                    "验证并恢复",
                ),
                Kind::Other => (
                    "目录里已有文件",
                    "未识别为可打开的工作区或备份。此处的文件会保留。",
                    "选择其他目录…",
                ),
                Kind::Unavailable => (
                    "暂时无法打开工作区",
                    "请核对工作区版本、目录和读取权限，也可以选择其他位置。",
                    "重新检查",
                ),
            }
        };
        window.set_window_title(if self.recheck {
            "mcbtodo · 核对准备结果"
        } else if reviewing {
            "mcbtodo · 核对新工作区"
        } else if member {
            "mcbtodo · 成员登录"
        } else if separate {
            "mcbtodo · 打开其他工作区"
        } else {
            match self.target.kind {
                Kind::Empty => "mcbtodo · 首次启动",
                Kind::Upgrade => "mcbtodo · 升级工作区",
                Kind::Backup => "mcbtodo · 恢复工作区",
                _ => "mcbtodo · 连接工作区",
            }
        });
        let c = colors();
        let migrating = reviewing || step == Next::Prepare;
        let compact = window.viewport_size().width < px(560.)
            || window.viewport_size().height < px(if migrating { 920. } else { 640. });
        let label = |text: &'static str| {
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        };
        let kind_label = if member {
            "成员登录  /  身份检查"
        } else if separate {
            "本机  /  独立窗口"
        } else {
            "本机工作区"
        };
        let mut panel = setup_panel(compact, kind_label, heading, copy);
        if cfg!(windows) && owner {
            panel = panel.child(caption(
                "请使用本机 NTFS 卷存放 SQLite 工作区、冷备份及恢复副本。",
            ));
        }
        if separate {
            panel = panel.child(caption("同一个核心服务一次只能使用一个工作区。若另一工作区正在使用中，本窗口不会停止服务或切走原窗口。").text_color(rgb(c.amber)));
        }
        if owner && let Some(old) = &self.target.preserved {
            panel = panel
                .child(div().child(format!("已保留 {} 的文件，不会自动导入。", old.display())));
        }
        if owner && !self.target.root.as_os_str().is_empty() {
            let path = if !cfg!(windows) && self.target.root == self.paths.vault_root() {
                "~/.mcbtodo/vault".to_owned()
            } else {
                self.target.root.display().to_string()
            };
            let mut position = row()
                .min_h(px(40.))
                .px_3()
                .py_1()
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(c.edge))
                .bg(rgb(c.soft))
                .child(icon(Icon::Folder, c.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(rgb(c.subtle))
                        .child(path),
                );
            if self.busy.is_none() {
                position = position.child(
                    control("select-directory")
                        .h(px(28.))
                        .px_1()
                        .text_color(rgb(c.accent))
                        .aria_label("选择目录  Ctrl O")
                        .child("选择…")
                        .on_click(cx.listener(|app, _, _, cx| app.browse(cx))),
                );
            }
            let mut names = column()
                .mt(px(if compact { 2. } else { 18. }))
                .gap(px(10.))
                .child(label(match kind {
                    Kind::Empty => "保存位置",
                    Kind::Backup => "备份与恢复位置",
                    Kind::Upgrade => "原工作区与新位置",
                    Kind::Current if reviewing => "核验通过的新目录",
                    _ => "当前目录",
                }))
                .child(position);
            if let Some(id) = self.root_id {
                names = names.child(caption(format!("根标识  {id}")));
            }
            panel = panel.child(names);
        }
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        if let Some(migration) = &mut self.migration {
            panel = panel.child(migration.details(self.busy.is_some(), window, cx));
        }
        if owner && step == Next::Connect && !self.waiting_for_path() {
            let mut input = Input::new(&self.zone)
                .bg(gpui_kit::rgb(crate::appearance::colors().field))
                .aria_label("本次显示时区")
                .disabled(self.busy.is_some())
                .h(px(40.))
                .w_full();
            if self.busy.is_none() {
                let view = cx.weak_entity();
                let current = self.zone.read(cx).value();
                // Keep the text field editable for every IANA zone. Selecting a
                // shortcut never attempts to connect or change the default.
                input = input.suffix(
                    Button::new("zone-presets")
                        .small()
                        .ghost()
                        .icon(IconName::ChevronDown)
                        .tooltip("常用时区，也可以直接输入时区名")
                        .dropdown_menu(move |mut menu, window, _| {
                            menu = menu
                                .scrollable(true)
                                .max_h((window.viewport_size().height / 2.).min(px(260.)));
                            for name in [
                                "Asia/Shanghai",
                                "Asia/Hong_Kong",
                                "Asia/Tokyo",
                                "Asia/Singapore",
                                "UTC",
                                "Europe/London",
                                "America/New_York",
                                "America/Los_Angeles",
                            ] {
                                let view = view.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(name)
                                        .checked(current.trim() == name)
                                        .on_click(move |_, w, cx| {
                                            let _ = view.update(cx, |app, cx| {
                                                if app.busy.is_none() && app.board.is_none() {
                                                    app.zone.update(cx, |s, cx| {
                                                        s.set_value(name, w, cx)
                                                    });
                                                    cx.notify();
                                                }
                                            });
                                        }),
                                );
                            }
                            menu
                        }),
                );
            }
            let mut zone = column()
                .mt(px(if compact { 2. } else { 10. }))
                .gap(px(10.))
                .child(label("显示时区"))
                .child(input);
            if !separate && !reviewing {
                zone = zone.child(caption("打开后记为默认工作区。时区仅作用于本次窗口。"));
            }
            panel = panel.child(zone);
        }
        if let Some(error) = &self.error {
            panel = panel.child(
                div()
                    .text_color(rgb(c.red))
                    .bg(rgb(c.error_fill))
                    .rounded_md()
                    .p_3()
                    .child(error.clone()),
            );
        }
        if let Some(phase) = self.busy {
            panel = panel.child(
                div()
                    .text_color(rgb(colors().accent))
                    .child(format!("正在{phase}…")),
            );
        } else {
            let label = if self.error.is_some() && kind == Kind::Current {
                "重试连接"
            } else {
                action
            };
            let mut actions = column().gap(px(if compact { 8. } else { 18. })).child(
                crate::components::primary_button("open", label)
                    .h(px(36.))
                    .on_click(cx.listener(|app, _, window, cx| app.open(window, cx))),
            );
            if owner && !self.waiting_for_path() && step != Next::Browse && !migrating {
                actions = actions.child(
                    control("browse")
                        .child(if !separate && CAN_MIGRATE {
                            "选择已有工作区、空目录或从备份恢复"
                        } else {
                            "选择其他目录…"
                        })
                        .text_color(rgb(c.accent))
                        .font_weight(FontWeight::MEDIUM)
                        .on_click(cx.listener(|app, _, _, cx| app.browse(cx))),
                );
            }
            if owner && !migrating {
                actions = actions.child(
                    control("open-remote")
                        .child("在新窗口连接远程工作区…")
                        .text_color(rgb(c.accent))
                        .on_click(cx.listener(|_, _, _, cx| {
                            let view = cx.weak_entity();
                            remote::choose(cx, move |err, cx| {
                                let _ = view.update(cx, |app, cx| {
                                    app.error = Some(format!("无法打开远程窗口 · {err}"));
                                    cx.notify();
                                });
                            });
                        })),
                );
            }
            if migrating {
                actions = actions.child(
                    control("cancel-upgrade")
                        .child("取消并保留原选择")
                        .on_click(cx.listener(|_, _, w, _| w.remove_window())),
                );
            }
            if separate || member {
                actions = actions.child(
                    control("close-setup")
                        .child("关闭此窗口")
                        .on_click(cx.listener(|_, _, w, _| w.remove_window())),
                );
            }
            panel = panel.child(actions);
        }
        setup_window("setup", window, &self.focus, compact, panel)
            .on_action(cx.listener(|app, _: &Continue, w, cx| app.open(w, cx)))
            .on_action(cx.listener(|app, _: &Browse, _, cx| app.browse(cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn before_resuming_setup_distinguish_upgrade_and_unconfirmed_preparation() {
        let error =
            anyhow::Error::new(SetupIssue::PreparationUnconfirmed).context("private /destination");
        let owner = setup_error(&error, false);
        assert!(owner.contains("结果未知") && owner.contains("核对"));
        assert!(!owner.contains("private") && !owner.contains("重试"));
        assert!(!setup_error(&error, true).contains("目录"));
        let error = anyhow::Error::new(ClientError::UpgradeRequired).context("private /database");
        let owner = setup_error(&error, false);
        assert!(owner.contains("升级") && !owner.contains("IPC") && !owner.contains("private"));
        assert!(!setup_error(&error, true).contains("private"));
    }

    #[test]
    fn service_read_failure_is_distinct_from_a_mismatch_and_neither_leaks() {
        for (issue, expected) in [
            (SetupIssue::UnitRead, "读取权限"),
            (SetupIssue::UnitMismatch, "启动命令"),
        ] {
            let error = anyhow::Error::new(issue).context("private /unit");
            let owner = setup_error(&error, false);
            assert!(owner.contains(expected) && owner.contains("已保留原配置"));
            assert!(!owner.contains("private"));
            assert_eq!(
                owner.contains("启动命令"),
                issue == SetupIssue::UnitMismatch
            );
            let member = setup_error(&error, true);
            assert!(!member.contains("private") && !member.contains("配置"));
        }
    }

    #[test]
    fn untrusted_text_cannot_mimic_a_service_conflict() {
        let err =
            anyhow::anyhow!("synthetic private already exists mcbtodo serve without overwriting");
        let msg = setup_error(&err, false);
        assert!(
            !msg.contains("启动命令") && !msg.contains("private"),
            "{msg}"
        );
    }

    use super::*;

    #[test]
    fn all_six_directory_states_have_a_platform_and_identity_specific_action() {
        for can_migrate in [true, false] {
            for role in [Purpose::Start, Purpose::Separate, Purpose::Member] {
                assert_eq!(next_step(Kind::Current, role, can_migrate), Next::Connect);
                assert_eq!(next_step(Kind::Unavailable, role, can_migrate), Next::Check);
            }
            for kind in [Kind::Other, Kind::Empty, Kind::Backup, Kind::Upgrade] {
                assert_eq!(
                    next_step(kind, Purpose::Separate, can_migrate),
                    Next::Browse
                );
                assert_eq!(next_step(kind, Purpose::Member, can_migrate), Next::Check);
            }
            assert_eq!(
                next_step(Kind::Other, Purpose::Start, can_migrate),
                Next::Browse
            );
            assert_eq!(
                next_step(Kind::Empty, Purpose::Start, can_migrate),
                Next::Connect
            );
            for kind in [Kind::Backup, Kind::Upgrade] {
                assert_eq!(
                    next_step(kind, Purpose::Start, can_migrate),
                    if can_migrate {
                        Next::Prepare
                    } else {
                        Next::Browse
                    }
                );
            }
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[test]
    fn desktop_owner_must_review_the_copy_before_connecting() {
        for kind in [Kind::Upgrade, Kind::Backup] {
            assert_eq!(next_step(kind, Purpose::Start, CAN_MIGRATE), Next::Prepare);
        }
    }

    #[test]
    fn old_roots_and_backups_never_use_one_step_connect() {
        for kind in [Kind::Upgrade, Kind::Backup] {
            assert_ne!(next_step(kind, Purpose::Start, true), Next::Connect);
        }
    }

    #[test]
    fn secondary_and_member_windows_cannot_initialize_an_empty_folder_or_select_it() -> Result<()> {
        let home = tempfile::tempdir()?;
        let paths = WorkspacePaths::from_home(home.path().canonicalize()?);
        let root = paths.home_dir().join("unpublished");
        let target = Target::discover(&paths, Some(&root))?;
        assert_eq!(target.kind, Kind::Empty);
        for purpose in [Purpose::Separate, Purpose::Member] {
            let (ready, result) = connect(
                target.clone(),
                &paths,
                purpose,
                None,
                Tz::UTC,
                Opening::default(),
            );
            assert!(result.is_err());
            assert_eq!(ready.kind, Kind::Empty);
            assert!(!root.try_exists()?);
            assert!(!paths.state_dir().try_exists()?);
        }
        Ok(())
    }

    #[test]
    fn member_failure_never_exposes_the_owner_directory_or_raw_error() {
        let mismatch = anyhow::Error::new(SetupIssue::Incompatible).context("/private/example");
        assert!(setup_error(&mismatch, false).contains(mcbtodo_client::WORKSPACE_CONTRACT));
        assert!(setup_error(&mismatch, true).contains("不兼容"));
        assert!(!setup_error(&mismatch, true).contains("private"));
        let private = anyhow::anyhow!("unreadable /private/example");
        assert!(!setup_error(&private, true).contains("private"));
        let denied = anyhow::Error::new(ClientError::PermissionDenied).context("/private/example");
        let summary = setup_error(&denied, true);
        assert!(summary.contains("读取权限") && !summary.contains("private"));
        for (error, label) in [
            (ClientError::Unavailable, "无法连接"),
            (ClientError::Incompatible, "IPC"),
            (ClientError::RootChanged, "变化"),
        ] {
            assert!(setup_error(&error.into(), false).contains(label));
        }
    }

    #[test]
    fn an_invalid_zone_cannot_be_silently_replaced_by_a_default() {
        assert_eq!(
            checked_zone(" Asia/Shanghai  ").unwrap(),
            chrono_tz::Asia::Shanghai
        );
        assert_eq!(checked_zone("UTC").unwrap(), Tz::UTC);
        assert!(checked_zone("unrecognized").is_err());
        assert!(checked_zone("").is_err());
    }
}
