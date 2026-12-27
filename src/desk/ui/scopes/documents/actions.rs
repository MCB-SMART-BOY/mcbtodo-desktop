//! Document actions always originate from the currently authorized revision.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::desk::ui::scopes) enum Menu {
    Actions,
    Collections,
}

pub(in crate::desk::ui::scopes) fn header_prefix<'a>(
    value: &'a str,
    label: Option<&str>,
) -> Option<&'a str> {
    let (header, _) = value.split_once('\n')?;
    let title = header.trim_end_matches('\r');
    if title.trim().is_empty()
        || !(title.starts_with("# ")
            || Some(title) == label
                && !title.starts_with(['-', '*', '>', '#', ' ', '\t', '`', '~']))
    {
        return None;
    }
    Some(&value[..header.len() + 1])
}

impl Workbench {
    pub(super) fn toggle_pin(&mut self, id: Id, cx: &mut Context<Self>) {
        if self.room.document != Some(id) {
            return;
        }
        let shelf = &mut self.room.library.shelf;
        shelf.fix(id);
        if !shelf.pinned.remove(&id) {
            shelf.pinned.insert(id);
            self.room.library.folded.remove(tabs::GROUPS[0]);
        }
        self.room.library.menu = None;
        cx.notify();
    }
    pub(super) fn pin_icon(&self, pinned: bool) -> Div {
        icon(
            Icon::Pin,
            if pinned {
                colors().accent
            } else {
                colors().muted
            },
        )
    }
    pub(super) fn document_editor(
        &self,
        edit: &Editor,
        mut head: Div,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut sheet = note_sheet(width).min_h_0().pb_4();
        if let DocumentEdit::Body(prefix) = &edit.document {
            let name = prefix.trim().trim_start_matches("# ").to_owned();
            head = head.child(control("edit-document-heading").child("编辑标题").on_click(
                cx.listener(|a, _, w, cx| {
                    let Some(e) = &mut a.room.editor else {
                        return;
                    };
                    let full = e.text(cx);
                    e.document = DocumentEdit::Raw;
                    e.field.update(cx, |s, cx| {
                        s.set_value(full, w, cx);
                        s.set_cursor_position(end_of_input(""), w, cx);
                        s.focus(w, cx);
                    });
                    cx.notify();
                }),
            ));
            sheet = sheet.child(head).child(
                note_title(width)
                    .flex_none()
                    .mt(px(12.))
                    .mb(px(18.))
                    .child(name),
            );
        } else {
            sheet = sheet.child(head);
        }
        sheet
            .child(caption("Markdown 源码　·　Ctrl S 保存").flex_none().mb_3())
            .child(
                div().flex_1().min_h_0().overflow_hidden().child(
                    Textarea::new(&edit.field)
                        .disabled(!self.can_write())
                        .appearance(false)
                        .aria_label("编辑正文")
                        .text_size(px(14.))
                        .line_height(px(28.))
                        .h(gpui_kit::relative(1.)),
                ),
            )
    }

    pub(in crate::desk::ui::scopes) fn note_dialog(
        &self,
        edit: &Editor,
        env: &Environment,
        cx: &mut Context<Self>,
    ) -> Div {
        let extract = matches!(edit.op, Operation::Extract(..));
        let mut panel = dialog_surface("note-dialog")
            .child(room_dialog_header(
                if extract {
                    "从笔记提取工作"
                } else {
                    "新建笔记"
                },
                cx,
            ))
            .child(caption("当前范围"))
            .child(div().child(label(env, edit.scope)))
            .child(caption(if extract { "工作标题" } else { "标题" }))
            .child(
                Textarea::new(&edit.field)
                    .disabled(!self.can_write())
                    .aria_label("标题")
                    .h(px(48.)),
            );
        if let Operation::Extract(id, revision) = edit.op {
            panel = panel
                .child(caption(format!(
                    "将关联整篇《{}》 · 修订 {}。保留原文，工作读者不会因此获得原文权限。",
                    label(env, id),
                    short(revision)
                )))
                .child(self.edit_actions(edit, cx));
        } else {
            panel = panel
                .child(caption("目录"))
                .child(
                    chrome::segments().children(["项目资料","日常记录"].into_iter().enumerate().map(|(i,name)|{
                        let daily=i==1;
                        chrome::segment(name,matches!(edit.document,DocumentEdit::Title{daily:value}if value==daily),94.)
                            .on_click(cx.listener(move|a,_,w,cx|{
                                if let Some(edit)=&mut a.room.editor && matches!(edit.document,DocumentEdit::Title{..}){
                                    edit.document=DocumentEdit::Title{daily};
                                    edit.field.update(cx,|s,cx|s.focus(w,cx));
                                    cx.notify();
                                }
                            }))
                    })),
                )
                .child(caption("创建后先写正文，保存时写入当前范围。"))
                .child(
                    row()
                        .justify_end()
                        .child(
                            control("cancel-note")
                                .child(if edit.discard {
                                    "放弃修改"
                                } else {
                                    "取消"
                                })
                                .on_click(cx.listener(|a, _, w, cx| {
                                    a.dismiss_room(w, cx);
                                })),
                        )
                        .child(
                            primary_button("create-note", "创建")
                                .on_click(cx.listener(|a, _, w, cx| a.save_room(w, cx))),
                        ),
                );
        }
        dialog_overlay(panel)
    }
    pub(in crate::desk::ui::scopes) fn document_menu(
        &self,
        env: &Environment,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let menu = self.room.library.menu?;
        let id = self.room.document?;
        let doc = env.resources.iter().find(|r| r.id == id)?;
        let rev = doc.revision;
        let editable = env.editable && self.can_write() && self.offline.is_none();
        let mut panel = dialog_surface("document-menu")
            .occlude()
            .gap_1()
            .on_mouse_down_out(cx.listener(|a, _, _, cx| {
                a.room.library.menu = None;
                cx.notify();
            }));
        let collections = matches!(menu, Menu::Collections);
        panel = panel.child(room_dialog_header(
            if collections {
                "文档收录"
            } else {
                "文档操作"
            },
            cx,
        ));
        if collections {
            panel = panel.child(caption(label(env, id)).mb_2());
            for scope in &env.scopes {
                let home = scope.id;
                let collected = env.members.iter().any(|m| m.scope == home && m.item == id);
                let mut line = row()
                    .flex_none()
                    .h(px(36.))
                    .gap_2()
                    .child(icon(Icon::Folder, colors().muted))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(scope.name.clone()),
                    );
                if home == doc.home {
                    line = line.child(caption("归属"));
                }
                if editable && (home != doc.home || collected) {
                    let (text, op) = if collected {
                        (
                            "移出集合",
                            ResourceEdit::Remove {
                                scope: home,
                                item: id,
                            },
                        )
                    } else {
                        (
                            "收录",
                            ResourceEdit::Collect {
                                scope: home,
                                item: id,
                            },
                        )
                    };
                    line = line.child(self.action(format!("doc-membership-{home}"), text, op, cx));
                } else if collected {
                    line = line.child(caption("已收录"));
                }
                panel = panel.child(line);
            }
            panel = panel.child(caption("收录共享同一修订，不复制正文，也不改变读取权限。"));
        } else {
            let item = |name: &'static str, kind| {
                control(name)
                    .flex_none()
                    .w_full()
                    .h(px(38.))
                    .justify_start()
                    .gap_3()
                    .child(icon(kind, colors().subtle))
                    .child(name)
            };
            let pinned = self.room.library.shelf.pinned.contains(&id);
            panel = panel
                .child(
                    item(
                        if pinned {
                            "取消置顶"
                        } else {
                            "置顶笔记"
                        },
                        Icon::Pin,
                    )
                    .on_click(cx.listener(move |a, _, _, cx| a.toggle_pin(id, cx))),
                )
                .child(
                    item("管理收录范围", Icon::Layers).on_click(cx.listener(|a, _, _, cx| {
                        a.room.library.menu = Some(Menu::Collections);
                        cx.notify();
                    })),
                );
            if editable && doc.home == self.shown.scope && doc.media == "text/markdown" {
                panel = panel.child(
                    item("提取工作", Icon::Plus)
                        .keep_text_selection("menu-passage")
                        .on_click(cx.listener(move |a, _, w, cx| {
                            a.room.library.menu = None;
                            a.edit_object(Operation::Extract(id, rev), w, cx);
                        })),
                );
            }
            panel = panel
                .child(
                    item("在会话中讨论", Icon::Chat)
                        .on_click(cx.listener(move |a, _, w, cx| a.ask_document(id, w, cx))),
                )
                .child(
                    item(
                        if doc.media == "text/markdown" {
                            "导出 Markdown"
                        } else {
                            "导出文本"
                        },
                        Icon::Book,
                    )
                    .on_click(cx.listener(move |a, _, _, cx| a.export_document(id, rev, cx))),
                )
                .child(div().h(px(1.)).my_1().bg(rgb(colors().rule)))
                .child(
                    item("折叠全部目录", Icon::Folder).on_click(cx.listener(|a, _, _, cx| {
                        a.room.library.folded.extend(tabs::GROUPS);
                        a.room.library.menu = None;
                        cx.notify();
                    })),
                );
        }
        Some(dialog_overlay(panel))
    }
    pub(super) fn ask_document(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        self.room.library.menu = None;
        if self.sending || self.room.editing() || self.form.is_some() || self.read_denied {
            return;
        }
        self.discuss_document(id, w, cx);
    }
    fn export_document(&mut self, id: Id, rev: Id, cx: &mut Context<Self>) {
        self.room.library.menu = None;
        cx.notify();
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        let Some(doc) = env
            .resources
            .iter()
            .find(|r| r.id == id && r.revision == rev)
        else {
            return;
        };
        if self.source_text(id, rev).is_none() {
            return;
        }
        let ext = if doc.media == "text/markdown" {
            "md"
        } else {
            "txt"
        };
        let filename = format!(
            "{}.{}",
            label(env, id)
                .chars()
                .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-'))
                .take(60)
                .collect::<String>(),
            ext
        );
        #[cfg(target_os = "android")]
        {
            let pick = (cx.global::<crate::AndroidHost>().export_document)(filename);
            let ticket = self.room.load;
            cx.spawn(async move |this, cx| {
                let result = match pick.await {
                    Ok(None) => return,
                    Err(error) => Err(error),
                    Ok(Some(write)) => {
                        // The picker can outlive the current window, authority,
                        // library or revision. The host has no text until here.
                        let target = this.update(cx, |a, _| {
                            if a.read_denied || a.room.load != ticket || a.room.document != Some(id)
                            {
                                return None;
                            }
                            a.source_text(id, rev)?;
                            Some(a.shown.clone())
                        });
                        let Ok(Some(desk)) = target else {
                            let _ = this.update(cx, |a, cx| {
                                a.error = Some("权限、工作区或文档修订已变化，未写入文件。".into());
                                cx.notify();
                            });
                            return;
                        };
                        // Catch a revoked grant or a newer cursor even before
                        // the next board poll reaches this view.
                        let fresh = cx
                            .background_spawn(async move {
                                let env = desk.environment_if_current().ok()??;
                                if !env
                                    .resources
                                    .iter()
                                    .any(|r| r.id == id && r.revision == rev)
                                {
                                    return None;
                                }
                                let text = desk.read_resource(id, rev).ok()?;
                                Some((desk, text))
                            })
                            .await;
                        let Ok(Some(text)) = this.update(cx, |a, cx| {
                            let current = fresh.filter(|(desk, text)| {
                                !a.read_denied
                                    && a.room.load == ticket
                                    && a.room.document == Some(id)
                                    && desk.scope == a.shown.scope
                                    && desk.view.cursor == a.shown.view.cursor
                                    && desk.view.date == a.shown.view.date
                                    && a.source_text(id, rev) == Some(text.as_str())
                            });
                            if current.is_none() {
                                a.error = Some("无法确认当前文档与读取权限，未写入文件。".into());
                                cx.notify();
                            }
                            current.map(|(_, text)| text)
                        }) else {
                            return;
                        };
                        cx.background_spawn(async move { write(text) }).await
                    }
                };
                let _ = this.update(cx, |a, cx| {
                    match result {
                        Ok(sha) => {
                            a.notice = Some(format!("已导出并回读核对当前修订。SHA-256 {sha}"))
                        }
                        Err(error) => {
                            a.error =
                                Some(format!("未能核对导出文件，请保留原文并另选新文件。{error}"))
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        #[cfg(not(target_os = "android"))]
        {
            let dir = std::env::home_dir().unwrap_or_default();
            let pick = cx.prompt_for_new_path(&dir, Some(&filename));
            let ticket = self.room.load;
            cx.spawn(async move |this, cx| {
                let Ok(Ok(Some(path))) = pick.await else {
                    return;
                };
                let Ok(Some(text)) = this.update(cx, |a, _| {
                    if a.read_denied || a.room.load != ticket || a.room.document != Some(id) {
                        return None;
                    }
                    a.source_text(id, rev).map(str::to_owned)
                }) else {
                    return;
                };
                let result = cx
                    .background_spawn(async move {
                        use std::io::Write;
                        let mut file = std::fs::OpenOptions::new()
                            .create_new(true)
                            .write(true)
                            .open(path)?;
                        file.write_all(text.as_bytes())
                    })
                    .await;
                let _ = this.update(cx, |a, cx| {
                    match result {
                        Ok(()) => a.notice = Some("已导出当前修订。".into()),
                        Err(e) => a.error = Some(format!("导出失败，已有文件不会被覆盖。{e}")),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

#[test]
fn separating_a_title_keeps_the_original_source_and_line_endings() {
    let text = "# 记录\r\n\r\n事项";
    let prefix = header_prefix(text, None).unwrap();
    assert_eq!(prefix, "# 记录\r\n");
    assert_eq!(header_prefix("标题\n正文", Some("标题")), Some("标题\n"));
    assert_eq!(header_prefix("- [ ] 示例\n正文", None), None);
    assert_eq!(header_prefix("# 只有一行", None), None);
}
