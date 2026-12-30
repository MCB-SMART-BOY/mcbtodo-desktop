//! Reuse the conversation's @ sheet. Querying does not open the file.
use super::*;

pub(in crate::desk::ui::materials) struct Browser {
    folder: Folder,
    recipient: Recipient,
    field: Entity<InputState>,
}

impl Workbench {
    pub(in crate::desk::ui::materials::files) fn browse_attached_project(
        &mut self,
        path: PathBuf,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.browse_project_query(path, String::new(), None, w, cx);
    }

    pub(in crate::desk::ui::materials) fn browse_project_query(
        &mut self,
        path: PathBuf,
        query: String,
        mention: Option<PendingMention>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.pick_snapshot(w, cx) else {
            return;
        };
        let desk = Arc::clone(&self.shown);
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_spawn(async move { Folder::list(&desk.project_picker_root()?, &path) })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                if !pending.stays(app) {
                    if app.materials.pending == Some(pending.key) {
                        app.materials.pending = None;
                        app.materials.browser = None;
                        app.materials.warning = Some("接收方已变化，未列出文件。".into());
                        cx.notify();
                    }
                    return;
                }
                app.materials.pending = None;
                match result {
                    Ok(folder) => {
                        if let Some(edit) = mention {
                            edit.clear(app, w, cx);
                        }
                        app.show_project_folder(folder, pending.recipient, query, w, cx);
                    }
                    Err(_) => {
                        app.materials.warning =
                            Some("目录、权限或忽略规则已变化，请核对项目。".into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_project_folder(
        &mut self,
        folder: Folder,
        recipient: Recipient,
        query: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = cx.new(|cx| InputState::new(w, cx).placeholder("在此文件夹中查找"));
        if !query.is_empty() {
            field.update(cx, |s, cx| s.set_value(query, w, cx));
        }
        cx.subscribe_in(&field, w, |app, field, event: &InputEvent, w, cx| {
            let Some(browser) = app.materials.browser.as_ref() else {
                return;
            };
            if field != &browser.field || field.read(cx).is_composing() {
                return;
            }
            match event {
                InputEvent::PressEnter { .. } => {
                    let found = browser.folder.matches(&field.read(cx).value());
                    if let [item] = found.as_slice() {
                        app.use_project_entry((*item).clone(), w, cx);
                    } else {
                        app.materials.warning = Some("请点选一项，或缩小搜索范围。".into());
                        cx.notify();
                    }
                }
                InputEvent::Change => {
                    app.materials.warning = None;
                    cx.notify();
                }
                _ => {}
            }
        })
        .detach();
        field.update(cx, |s, cx| s.focus(w, cx));
        self.materials.browser = Some(Browser {
            folder,
            recipient,
            field,
        });
    }

    fn use_project_entry(&mut self, entry: Entry, w: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = &self.materials.browser else {
            return;
        };
        if entry.path.parent() != Some(&browser.folder.path)
            || browser.recipient != Recipient::current(&self.shown)
        {
            return;
        }
        if entry.directory {
            self.browse_attached_project(entry.path, w, cx);
            return;
        }
        self.preview_project_file(entry, None, w, cx);
    }

    pub(in crate::desk::ui::materials) fn preview_project_file(
        &mut self,
        entry: Entry,
        mention: Option<PendingMention>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.pick_snapshot(w, cx) else {
            return;
        };
        let desk = Arc::clone(&self.shown);
        w.focus(&self.focus, cx);
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    entry
                        .read(&desk.project_picker_root()?)
                        .map(|file| vec![file])
                })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                let result = result.map_err(|_: anyhow::Error| {
                    anyhow::anyhow!("文件或权限已变化，也可能超出大小限制。请重新选择。")
                });
                let before = app.materials.files.len();
                app.receive_files(pending, result, cx);
                if let Some(edit) = mention
                    && app.materials.files.len() > before
                {
                    edit.clear(app, w, cx);
                }
            });
        })
        .detach();
    }

    pub(in crate::desk::ui::materials) fn back_from_files(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(b) = self.materials.browser.as_ref() else {
            return false;
        };
        if !b.field.read(cx).is_composing() {
            self.materials.browser = None;
            self.materials.warning = None;
            self.materials.pending = None;
            w.focus(&self.focus, cx);
            cx.notify();
        }
        true
    }

    pub(in crate::desk::ui::materials) fn project_browser(
        &self,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let b = self.materials.browser.as_ref()?;
        let folder = &b.folder;
        let mut nav = row().flex_none().min_w_0().gap_1().child(
            control("leave-project-folder")
                .child("返回")
                .on_click(cx.listener(|app, _, w, cx| {
                    app.back_from_files(w, cx);
                })),
        );
        if b.recipient != Recipient::current(&self.shown)
            || !self.shown.agent_access().focus
            || self.read_denied
            || self.offline.is_some()
        {
            return Some(nav.child(caption("接收方或权限已变化")));
        }
        let path = if let Some(parent) = folder.path.parent() {
            let parent = parent.to_owned();
            nav = nav.child(
                control("parent-folder")
                    .child("上一级")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.browse_attached_project(parent.clone(), w, cx)
                    })),
            );
            folder.path.display().to_string()
        } else {
            "项目文件".into()
        };
        let found = folder.matches(&b.field.read(cx).value());
        nav = nav.child(div().flex_1().min_w_0().truncate().child(path));
        let mut rows = column()
            .id(("project-list", b.field.entity_id()))
            .min_h_0()
            .overflow_y_scroll()
            .h(px((height - 370.).clamp(
                68.,
                (folder.entries.len().clamp(2, 10) * 34) as f32,
            )));
        if found.is_empty() {
            rows = rows.child(caption("没有匹配项。只显示可选文件和文件夹。").py_2());
        }
        let more = found.len() == DISPLAY;
        for (i, item) in found.into_iter().enumerate() {
            let entry = item.clone();
            rows = rows.child(
                control(("directory-entry", i))
                    .w_full()
                    .h(px(34.))
                    .flex_none()
                    .gap_2()
                    .child(icon(
                        if item.directory {
                            Icon::Folder
                        } else {
                            Icon::File
                        },
                        colors().subtle,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(item.name().to_owned()),
                    )
                    .when(item.directory, |r| {
                        r.child(icon(Icon::Right, colors().muted))
                    })
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.use_project_entry(entry.clone(), w, cx)
                    })),
            );
        }
        Some(
            column()
                .min_h_0()
                .gap_1()
                .child(nav)
                .child(Input::new(&b.field))
                .child(rows)
                .child(
                    caption(if folder.truncated {
                        "目录过大，已限制读取。可改用其他文件…"
                    } else if more {
                        "仅列出前 100 项。输入名称缩小范围。"
                    } else {
                        "点文件查看快照。只剩一项时可按回车。"
                    })
                    .truncate(),
                ),
        )
    }
}
