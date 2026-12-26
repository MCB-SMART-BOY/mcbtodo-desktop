//! The first action only verifies and publishes a copy. The second confirms
//! the reviewed epoch, opens the workbench and remembers its location.
use super::*;
use mcbtodo_client::desk::workspace::{Migration, Prepared};
use std::sync::Arc;

pub(super) struct Wizard {
    plan: Migration,
    manager: Option<Entity<InputState>>,
    pub(super) ready: Option<Arc<Prepared>>,
}

fn manager_id(value: &str) -> Result<Option<Id>> {
    let text = value.trim();
    if text.is_empty() {
        return Ok(None);
    }
    Ok(Some(text.parse().map_err(|_| {
        anyhow::anyhow!("请输入有效的根管理员 UUID，或留空由核心识别。")
    })?))
}

impl Wizard {
    pub(super) fn plan(target: &Target, paths: &WorkspacePaths) -> Result<Self> {
        Ok(Self {
            plan: Migration::plan(target, paths)?,
            manager: None,
            ready: None,
        })
    }

    pub(super) fn details(
        &mut self,
        busy: bool,
        window: &mut Window,
        cx: &mut Context<Setup>,
    ) -> impl IntoElement {
        let c = colors();
        let mut details = column().gap_2().text_size(px(14.)).whitespace_normal();
        if let Some(backup) = self.plan.backup() {
            details = details.child(caption(format!("未加密的冷备份  {}", backup.display())));
        }
        if let Some(prepared) = &self.ready {
            let review = prepared.review();
            details = details
                .child(format!(
                    "历史序号 {} → {}  ·  修订 {}  ·  用户 {}",
                    review.source.seq, review.head.seq, review.revisions, review.users
                ))
                .child(caption(format!(
                    "原世代  {}\n新世代  {}",
                    review.source.epoch, review.head.epoch
                )))
                .child(caption(format!(
                    "本机管理员  {}  ·  {}",
                    review.manager.name, review.manager.id
                )))
                .child(caption(format!(
                    "已关闭会话 {}  ·  失效授权 {}  ·  有效根管理授权 {}",
                    review.closed_sessions, review.inactive_grants, review.management_grants
                )))
                .child(
                    caption("切换后先核对根管理授权和团队名册，补做备份之后的撤权，再重新授权并签发登录文件。请保持原库离线，两边的后续写入不会合并。")
                        .text_color(rgb(c.amber)),
                );
        } else {
            let input = self.manager.get_or_insert_with(|| {
                let field = cx.new(|cx| {
                    InputState::new(window, cx).placeholder("可留空，多个管理员时填写 UUID")
                });
                cx.subscribe_in(&field, window, |app, _, event: &InputEvent, w, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        app.open(w, cx);
                    }
                })
                .detach();
                field
            });
            details = details
                .child(div().text_color(rgb(c.accent)).child(format!(
                    "新位置  {}",
                    self.plan.destination().display()
                )))
                .child(caption("先核对未决提交，退出原库的所有客户端，停止服务和同步。请核对新位置，已有目录会保留。新库将关闭旧会话、撤销普通授权，保留根管理授权。")
                    .text_color(rgb(c.amber)))
                .child(caption("本机根管理员"))
                .child(Input::new(input)
                    .aria_label("本机根管理员 UUID")
                    .disabled(busy)
                    .h(px(36.))
                    .w_full());
        }
        details
    }
}

impl Setup {
    pub(super) fn prepare_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(wizard) = &self.migration else {
            self.error = Some("请重新选择原目录并核对新位置。".into());
            cx.notify();
            return;
        };
        let manager = match wizard
            .manager
            .as_ref()
            .map(|field| manager_id(&field.read(cx).value()))
            .transpose()
        {
            Ok(value) => value.flatten(),
            Err(error) => {
                self.error = Some(setup_error(&error, false));
                cx.notify();
                return;
            }
        };
        let plan = wizard.plan.clone();
        let paths = self.paths.clone();
        let previous = self.target.kind;
        self.busy = Some(phase(previous));
        self.error = None;
        window.focus(&self.focus, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { plan.prepare(&paths, manager) })
                .await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.busy = None;
                match result {
                    Ok(prepared) => {
                        app.target = prepared.target();
                        app.root_id = Some(prepared.review().head.root);
                        app.published = Some(previous);
                        if let Some(wizard) = &mut app.migration {
                            wizard.ready = Some(Arc::new(prepared));
                        }
                    }
                    Err(error) => {
                        let reason = setup_error(&error, false);
                        app.error = Some(format!(
                            "{}失败。{reason} 未切换默认工作区。",
                            phase(previous)
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_manager_must_be_an_id() {
        assert_eq!(manager_id("  ").unwrap(), None);
        assert!(manager_id("owner").is_err());
        let id = Id::new_v4();
        assert_eq!(manager_id(&format!(" {id} ")).unwrap(), Some(id));
    }
}
