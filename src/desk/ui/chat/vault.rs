//! These are local SDK commands, never prompts. Each grant first shows the
//! current SDK status, then requires a separate click in the same context.
use super::*;
use gpui_kit::{
    Anchor,
    component::{
        button::{Button, ButtonVariants as _},
        menu::{DropdownMenu as _, PopupMenuItem},
    },
};

#[derive(Clone, Copy)]
struct Choice {
    label: &'static str,
    command: &'static str,
    confirm: Option<&'static str>,
}

const ROOT: &str = "/agent-root";
const CLI: &str = "/agent-cli";
const CHOICES: &[Choice] = &[
    Choice {
        label: "查看根目录状态",
        command: ROOT,
        confirm: None,
    },
    Choice {
        label: "信任此 Vault…",
        command: "/agent-root trust",
        confirm: Some(
            "请核对上方的目录。Codex 和 OpenCode 可读取普通文件、AGENTS.md 和 .agents/skills 的只读副本。即使未附上工作，文件也可能发往模型。",
        ),
    },
    Choice {
        label: "撤销信任并关闭 CLI",
        command: "/agent-root off",
        confirm: None,
    },
    Choice {
        label: "查看 CLI 状态",
        command: CLI,
        confirm: None,
    },
    Choice {
        label: "CLI 仅查询…",
        command: "/agent-cli read",
        confirm: Some("允许通过 mcbtodo CLI 查询。本范围的日程、依赖和计划可能发往模型。"),
    },
    Choice {
        label: "CLI 查询并申请写入…",
        command: "/agent-cli write",
        confirm: Some(
            "允许查询日程、依赖和计划，内容可能发往模型。每次写入仍需你单独批准。附上当前工作时 CLI 只读。",
        ),
    },
    Choice {
        label: "关闭 CLI",
        command: "/agent-cli off",
        confirm: None,
    },
];

impl Choice {
    fn first_command(self) -> &'static str {
        if self.confirm.is_none() {
            self.command
        } else if self.command.starts_with(ROOT) {
            ROOT
        } else {
            CLI
        }
    }
}

pub(super) struct Panel {
    receipt: Option<String>,
    choice: Choice,
    seen: Observation,
    chat: Id,
}

impl Workbench {
    fn vault_ready(&self) -> bool {
        self.page == Page::Chat
            && !self.sending
            && self.offline.is_none()
            && self.settings.is_none()
            && self.model_picker.is_none()
            && self.chat_rename.is_none()
            && self.form.is_none()
            && !self.shown.confirm
    }

    fn vault_command(&mut self, choice: Choice, w: &mut Window, cx: &mut Context<Self>) {
        // The composer can be temporarily hidden. Don't leave a hidden draft
        // focused while the user is reviewing permissions.
        w.focus(&self.focus, cx);
        self.chat_panels.context.clear_temporary();
        self.chat_panels.permission = Some(Panel {
            choice,
            seen: Observation::capture(&self.shown),
            chat: self.shown.conversation_id(),
            receipt: None,
        });
        self.submit(Source::VaultPermission(choice.first_command()), w, cx);
    }

    pub(super) fn vault_menu(&self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.weak_entity();
        let chat = self.shown.conversation_id();
        let seen = std::rc::Rc::new(Observation::capture(&self.shown));
        let desk = &self.shown;
        let can_set =
            desk.scope == desk.view.cursor.root && desk.is_owner() && desk.session_id().is_none();
        let enabled = self.vault_ready();
        Button::new("vault-permissions")
            .ghost()
            .accessibility_label("Vault 权限")
            .tooltip("核对本机 Codex 和 OpenCode 的文件和 CLI 权限，仅本机库主在根范围可修改")
            .child(icon(Icon::Lock, colors().muted))
            .child(if compact { "权限" } else { "Vault 权限" })
            .child(icon(Icon::Down, colors().muted))
            .dropdown_menu(move |mut menu, w, _| {
                menu = menu
                    .scrollable(true)
                    .max_h(w.viewport_size().height - px(66.));
                for &choice in CHOICES {
                    if choice.command == CLI {
                        menu = menu.separator();
                    }
                    let target = owner.clone();
                    let seen = seen.clone();
                    let check = matches!(choice.command, ROOT | CLI);
                    menu = menu.item(
                        PopupMenuItem::new(choice.label)
                            .disabled(!enabled || !check && !can_set)
                            .on_click(move |_, w, cx| {
                                let _ = target.update(cx, |app, cx| {
                                    if !app.vault_ready()
                                        || app.shown.conversation_id() != chat
                                        || !seen.same_scope(&app.shown)
                                    {
                                        return;
                                    }
                                    app.vault_command(choice, w, cx);
                                });
                            }),
                    );
                }
                menu
            })
            .anchor(Anchor::TopRight)
            .into_any_element()
    }

    pub(in crate::desk) fn clear_vault_prompt(&mut self) {
        self.chat_panels.permission = None;
    }

    pub(in crate::desk) fn show_vault_feedback(&mut self, command: &str, text: Option<String>) {
        if let Some(panel) = self.chat_panels.permission.as_mut()
            && panel.choice.first_command() == command
        {
            panel.receipt = text;
        }
    }

    pub(in crate::desk) fn checking_vault_permission(&self) -> bool {
        self.vault_panel()
            .is_some_and(|panel| panel.choice.confirm.is_some())
    }

    fn vault_panel(&self) -> Option<&Panel> {
        let panel = self.chat_panels.permission.as_ref()?;
        (self.vault_ready()
            && panel.receipt.is_some()
            && self.error.is_none()
            && self.shown.conversation_id() == panel.chat
            && panel.seen.same_scope(&self.shown))
        .then_some(panel)
    }

    pub(super) fn vault_receipt(&self, height: f32, cx: &mut Context<Self>) -> Option<Div> {
        let panel = self.vault_panel()?;
        let choice = panel.choice;
        let pending = choice.confirm.is_some();
        let dismiss = control("dismiss-vault-access")
            .child(if pending { "取消" } else { "关闭" })
            .on_click(cx.listener(|app, _, w, cx| {
                app.dismiss_chat_controls(w, cx);
            }));
        let mut actions = row().flex_none().justify_end().child(dismiss);
        if pending {
            let confirm = primary_button("grant-vault-access", choice.label.trim_end_matches('…'))
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.vault_panel().is_some_and(|p| {
                        p.choice.command == choice.command && p.choice.confirm.is_some()
                    }) {
                        app.vault_command(
                            Choice {
                                confirm: None,
                                ..choice
                            },
                            w,
                            cx,
                        );
                    }
                }));
            actions = actions.child(confirm);
        }
        // The status and risk disclosure share one scrollable region. Even on
        // a short screen the controls stay visible and the draft is untouched.
        let body = column()
            .id(format!("vault-status-{}", choice.first_command()))
            .gap_2()
            .max_h(px((height - 240.).clamp(80., 280.)))
            .overflow_y_scroll()
            .child(
                caption(panel.receipt.as_ref()?.clone())
                    .flex_none()
                    .text_color(rgb(colors().text))
                    .text_size(px(15.))
                    .line_height(px(22.)),
            )
            .children(
                choice
                    .confirm
                    .map(|notice| caption(notice).line_height(px(20.)).flex_none()),
            );
        let card = column()
            .flex_none()
            .gap_2()
            .rounded_lg()
            .bg(rgb(colors().panel))
            .border_1()
            .border_color(rgb(if pending {
                colors().amber
            } else {
                colors().border
            }))
            .p_3();
        let header = row()
            .child(icon(Icon::Lock, colors().muted))
            .child(section("Vault 权限"))
            .child(div().flex_1());
        Some(if pending {
            card.child(header).child(body).child(actions)
        } else {
            card.child(header.child(actions)).child(body)
        })
    }
}

#[test]
fn grants_always_check_status_first_and_never_use_the_composer() {
    for choice in CHOICES {
        let expected = match choice.command {
            "/agent-root trust" => ROOT,
            "/agent-cli read" | "/agent-cli write" => CLI,
            ROOT | CLI | "/agent-root off" | "/agent-cli off" => choice.command,
            _ => panic!("unexpected permission action"),
        };
        assert_eq!(choice.first_command(), expected);
        assert_eq!(choice.confirm.is_some(), expected != choice.command);
        let source = Source::VaultPermission(choice.command);
        assert!(source.chat().is_none());
        assert!(!source.is_edit());
    }
}
