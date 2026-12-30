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
            head = head.child(
                control("edit-document-heading")
                    .px_0()
                    .size(px(26.))
                    .aria_label("编辑标题")
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("编辑标题").build(w, cx)
                    })
                    .child(crate::icons::icon_at(Icon::Edit, colors().muted, 15.))
                    .on_click(cx.listener(|a, _, w, cx| {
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
                    })),
            );
            sheet = sheet.child(head).child(
                note_title(width)
                    .flex_none()
                    .mt(px(12.))
                    .mb(px(14.))
                    .child(name),
            );
        } else {
            sheet = sheet.child(head);
        }
        if matches!(&edit.source,directory::EditSource::Document{media,..} if media=="text/markdown")
        {
            sheet.child(self.markdown_editor(
                edit,
                width - 2. * reading_inset(width),
                "编辑正文",
                cx,
            ))
        } else {
            sheet.child(
                Textarea::new(&edit.field)
                    .disabled(!self.can_write())
                    .appearance(false)
                    .aria_label("编辑正文")
                    .h(gpui_kit::relative(1.)),
            )
        }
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
        let mut panel = dialog_surface("document-menu").gap_1();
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
                    item("附选段到会话", Icon::Paperclip)
                        .keep_text_selection("attach-document-passage")
                        .on_click(cx.listener(move |a, _, w, cx| {
                            a.room.library.menu = None;
                            if a.room.document == Some(id) {
                                a.attach_document_passage(id, rev, w, cx);
                            }
                        })),
                )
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
        Some(Self::dismissible(panel, cx, |a, _, cx| {
            a.room.library.menu = None;
            cx.notify();
        }))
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
        #[cfg(target_os = "android")]
        {
            let request = ExportRequest::new(&self.shown, &self.room, id, rev);
            if request.body(self).is_none() {
                self.error = Some("请在可读取此文档的工作范围中打开当前修订再导出。".into());
                return;
            }
            // Keep the observer local to this picker, including any time spent
            // waiting for the provider to open its streams. Never block GPUI.
            let origin = request.clone();
            let (mut observe, visible) = ExportRequest::visibility_check();
            let watch = cx.observe_self(move |app, _| observe(origin.body(app).is_some()));
            // Resource labels may be derived from the first line of private text.
            let pick = (cx.global::<crate::AndroidHost>().export_document)(
                ExportRequest::filename(&doc.media).into(),
            );
            cx.spawn(async move |this, cx| {
                let _watch = watch;
                let result = match pick.await {
                    Ok(None) => return,
                    Err(error) => Err(error),
                    Ok(Some(_)) if !visible() => return,
                    Ok(Some(write)) => {
                        let Ok(Some(desk)) =
                            this.update(cx, |a, _| request.body(a).map(|_| a.shown.clone()))
                        else {
                            return;
                        };
                        // An owner may still read an older revision by ID. Check
                        // the live inventory AFTER reading that exact revision.
                        let live = desk.clone();
                        let fresh = cx
                            .background_spawn(async move {
                                let text = desk.read_resource(id, rev).ok()?;
                                let env = desk.environment_if_current().ok()??;
                                ExportRequest::listed(&env, desk.scope, id, rev).then_some(text)
                            })
                            .await;
                        let Ok(Some(text)) = this.update(cx, |a, cx| {
                            let body = request.body(a)?;
                            if fresh.as_deref() != Some(body) {
                                a.error = Some("无法确认当前文档与读取权限，未写入文件。".into());
                                cx.notify();
                                return None;
                            }
                            fresh
                        }) else {
                            return;
                        };
                        if !visible() {
                            return;
                        }
                        let still_visible = visible.clone();
                        cx.background_spawn(async move {
                            write(
                                text,
                                Box::new(move || {
                                    use crate::AndroidAccess::*;
                                    if !still_visible() {
                                        return Err(Changed);
                                    }
                                    let env = live
                                        .environment_if_current()
                                        .map_err(|_| Unavailable)?
                                        .ok_or(Changed)?;
                                    (ExportRequest::listed(&env, live.scope, id, rev)
                                        && still_visible())
                                    .then_some(())
                                    .ok_or(Changed)
                                }),
                            )
                        })
                        .await
                    }
                };
                let _ = this.update(cx, |a, cx| {
                    // A late receipt must not describe a different open document.
                    if !visible() || request.body(a).is_none() {
                        return;
                    }
                    match result {
                        Ok(sha) => {
                            a.notice = Some(format!("已导出并回读核对当前修订。SHA-256 {sha}"))
                        }
                        Err(error) => {
                            a.error = Some(export_message(error).into());
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        #[cfg(not(target_os = "android"))]
        {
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

// Bind an Android picker to its originating view without retaining a second
// copy of the document body while a system activity is in front.
#[cfg(any(test, target_os = "android"))]
#[derive(Clone)]
struct ExportRequest {
    seen: Observation,
    load: u64,
    id: Id,
    revision: Id,
}

#[cfg(any(test, target_os = "android"))]
impl ExportRequest {
    fn new(desk: &Desk, room: &Room, id: Id, revision: Id) -> Self {
        Self {
            seen: Observation::capture(desk),
            load: room.load,
            id,
            revision,
        }
    }

    // Only the GPUI observer holds a strong reference. Closing the view,
    // dropping the observer or leaving the document revokes it permanently.
    fn visibility_check() -> (impl FnMut(bool), impl Fn() -> bool + Clone + Send) {
        let marker = std::sync::Arc::new(());
        let weak = std::sync::Arc::downgrade(&marker);
        let mut active = Some(marker);
        (
            move |current| {
                if !current {
                    active.take();
                }
            },
            move || weak.upgrade().is_some(),
        )
    }

    fn filename(media: &str) -> &'static str {
        if media == "text/markdown" {
            "mcbtodo-document.md"
        } else {
            "mcbtodo-document.txt"
        }
    }

    fn listed(env: &Environment, scope: Id, id: Id, revision: Id) -> bool {
        // An owner's inventory can include unrelated scopes. Keep legitimate
        // collected and descriptive links as well as documents owned here.
        env.scopes.iter().any(|entry| entry.id == scope)
            && visible_documents(env, scope).contains(&id)
            && env
                .resources
                .iter()
                .any(|r| r.id == id && r.revision == revision)
    }

    fn current<'a>(&self, desk: &Desk, room: &'a Room, visible: bool) -> Option<&'a str> {
        if !visible
            || self.load != room.load
            || self.seen != Observation::capture(desk)
            || !room.is_journal()
            || room.is_resource_map()
            || room.decision.is_some()
            || room.editing()
            || room.document != Some(self.id)
        {
            return None;
        }
        let (id, rev, body) = room.opened.as_ref()?;
        if (*id, *rev) != (self.id, self.revision) {
            return None;
        }
        Self::listed(room.visible_env(desk)?, desk.scope, *id, *rev).then_some(body)
    }

    #[cfg(target_os = "android")]
    fn body<'a>(&self, app: &'a Workbench) -> Option<&'a str> {
        // A modal can replace the reader without changing Page or the cursor.
        #[cfg(feature = "inbox")]
        if app.mail.open() {
            return None;
        }
        #[cfg(feature = "team")]
        if app.team_panel.reading.is_some() || app.background.viewing() {
            return None;
        }
        self.current(
            &app.shown,
            &app.room,
            app.view.visible
                && app.page == Page::Scopes
                && !app.read_denied
                && app.offline.is_none()
                && app.close_focus.is_none()
                && app.settings.is_none()
                && app.activity_focus.is_none()
                && !app.weekly.is_open()
                && app.lookup.is_none()
                && !app.workspace_open
                && !app.materials.open
                && app.form.is_none(),
        )
    }
}

#[cfg(any(test, target_os = "android"))]
fn export_message(error: crate::AndroidExportError) -> &'static str {
    use crate::{AndroidAccess, AndroidExportError::*};
    match error {
        Picker => "未能打开文件选择器，未写入文档内容。",
        Occupied => "所选文件已有内容，未写入文档内容。请新建文件。",
        Unreadable => "无法确认目标为空，未写入文档内容。请检查文件读取权限。",
        Access(AndroidAccess::Changed) => {
            "文档、视图或权限已变化，未写入文档内容。请重新核对当前修订。"
        }
        Access(AndroidAccess::Unavailable) => {
            "暂时无法核对读取权限，未写入文档内容。请检查工作区连接。"
        }
        Unconfirmed => "文件可能已写入，未能回读核验。请保留原文，勿使用未核验的文件。",
        Mismatch => "回读内容与原文不一致。请保留原文，勿使用该文件。",
    }
}

#[test]
fn export_distinguishes_refusal_from_unverified_output() {
    use crate::{AndroidAccess, AndroidExportError::*};
    for error in [
        Picker,
        Occupied,
        Unreadable,
        Access(AndroidAccess::Changed),
        Access(AndroidAccess::Unavailable),
    ] {
        assert!(export_message(error).contains("未写入文档内容"));
    }
    for error in [Unconfirmed, Mismatch] {
        let message = export_message(error);
        assert!(message.contains("保留原文") && !message.contains("未写入"));
    }
}

#[test]
fn android_export_cannot_resume_after_switching_back_or_closing_the_view() {
    let (mut observe, visible) = ExportRequest::visibility_check();
    let worker = visible.clone();
    observe(true);
    assert!(worker());
    observe(false);
    observe(true);
    assert!(!worker());
    assert!(!visible());

    let (observer, worker) = ExportRequest::visibility_check();
    assert!(worker());
    drop(observer);
    assert!(!worker());
}

#[test]
fn android_picker_never_uses_a_label_as_its_filename() {
    assert_eq!(
        ExportRequest::filename("text/markdown"),
        "mcbtodo-document.md"
    );
    assert_eq!(
        ExportRequest::filename("text/plain"),
        "mcbtodo-document.txt"
    );
}

#[test]
fn android_export_stays_with_the_original_view_scope_and_revision() {
    let mut desk = crate::desk::tests::desk();
    let (id, rev) = (Id::new_v4(), Id::new_v4());
    let mut env = super::super::test_environment(desk.scope, id, rev);
    env.cursor = desk.view.cursor.clone();
    env.date = desk.view.date;
    // An authorized document can belong to a different home scope.
    env.resources[0].home = Id::new_v4();
    let mut room = Room {
        observed_scope: Some(desk.scope),
        inventory: Some(env),
        ..Room::default()
    };
    room.select_document(id, true);
    let text = "仅本机核对123\r\n🙂";
    room.opened = Some((id, rev, text.into()));
    let request = ExportRequest::new(&desk, &room, id, rev);
    assert_eq!(request.current(&desk, &room, true), None);
    room.inventory
        .as_mut()
        .unwrap()
        .members
        .push(mcbtodo_client::model::workspace::Member {
            scope: desk.scope,
            item: id,
        });
    assert_eq!(request.current(&desk, &room, true), Some(text));
    assert_eq!(request.current(&desk, &room, false), None);
    room.library.map = Some(Default::default());
    assert_eq!(request.current(&desk, &room, true), None);
    room.library.map = None;
    let scopes = std::mem::take(&mut room.inventory.as_mut().unwrap().scopes);
    assert_eq!(request.current(&desk, &room, true), None);
    room.inventory.as_mut().unwrap().scopes = scopes;
    assert_eq!(request.current(&desk, &room, true), Some(text));
    let original = desk.clone();
    desk.scope = Id::new_v4();
    room.observed_scope = Some(desk.scope);
    assert_eq!(request.current(&desk, &room, true), None);
    desk = original.clone();
    room.observed_scope = Some(desk.scope);
    std::sync::Arc::make_mut(&mut desk.view).cursor.seq += 1;
    room.inventory.as_mut().unwrap().cursor = desk.view.cursor.clone();
    assert_eq!(request.current(&desk, &room, true), None);
    desk = original.clone();
    room.inventory.as_mut().unwrap().cursor = desk.view.cursor.clone();
    std::sync::Arc::make_mut(&mut desk.view).date = desk.view.date.succ_opt().unwrap();
    room.inventory.as_mut().unwrap().date = desk.view.date;
    assert_eq!(request.current(&desk, &room, true), None);
    desk = original;
    room.inventory.as_mut().unwrap().date = desk.view.date;
    room.inventory.as_mut().unwrap().resources[0].revision = Id::new_v4();
    assert_eq!(request.current(&desk, &room, true), None);
    room.inventory.as_mut().unwrap().resources[0].revision = rev;
    room.document = Some(Id::new_v4());
    assert_eq!(request.current(&desk, &room, true), None);
    room.document = Some(id);
    room.load += 1;
    assert_eq!(request.current(&desk, &room, true), None);
}
