//! A single human-picked excerpt. No chat log, prompt, credential, file path
//! or implicit assignment is appended to the new note.
use super::*;
use crate::workspace_client::Observation;
use std::ops::Range;

struct Draft {
    text: String,
    title: Range<usize>,
}
fn prepare(title: &str, body: &str) -> Result<Draft, &'static str> {
    if body.trim().is_empty() || body.contains('\0') {
        return Err("这份内容无法作为文字摘录。");
    }
    if body.len() > 384 * 1024 {
        return Err("这份内容太长。请选一段摘入手帐。");
    }
    let text = format!("# {title}\n\n{body}");
    Ok(Draft {
        text,
        title: 2..2 + title.len(),
    })
}
#[cfg(any(test, all(mcb_chat_history, target_os = "linux")))]
fn literal(body: &str) -> String {
    // Keep even a pasted closing fence literal, without interpreting markup.
    let longest = body
        .lines()
        .map(|l| l.trim_start().bytes().take_while(|b| *b == b'~').count())
        .max()
        .unwrap_or(0);
    let fence = "~".repeat((longest + 1).max(3));
    let nl = if body.ends_with('\n') { "" } else { "\n" };
    format!("{fence}text\n{body}{nl}{fence}")
}

impl Workbench {
    fn can_extract_note(&self, cx: &App) -> bool {
        self.page == Page::Chat
            && self.settings.is_none()
            && self.can_write()
            && self.form.is_none()
            && !self.shown.confirm
            && !self.read_denied
            && self.offline.is_none()
            && !self.sending
            && self.nav.shift.is_none()
            && !self.room.editing()
            && self.room.decision.is_none()
            && !self.input.read(cx).is_composing()
            && !self.parked()
    }

    #[cfg(all(mcb_chat_history, target_os = "linux"))]
    pub(in crate::desk::ui) fn file_to_note(
        &mut self,
        data: &mcbtodo_client::desk::TurnAttachment,
        still_open: impl FnOnce(&Self) -> bool + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(png) = data.as_png() {
            if let Some(markup) = prose::render::image_markup(png) {
                self.excerpt_note("图片摘录", &markup, still_open, w, cx)
            } else {
                self.error = Some("图片超过手帐的大小限制，请先选用较小的图片。".into());
                cx.notify();
            }
        } else if let Some((_, body)) = data.as_text() {
            self.excerpt_note("文件摘录", &literal(body), still_open, w, cx);
        }
    }

    pub(in crate::desk::ui) fn excerpt_note(
        &mut self,
        title: &'static str,
        body: &str,
        still_visible: impl FnOnce(&Self) -> bool + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_extract_note(cx) {
            return;
        }
        let draft = match prepare(title, body) {
            Ok(d) => d,
            Err(reason) => {
                self.error = Some(reason.into());
                cx.notify();
                return;
            }
        };
        // Ask for a fresh inventory under the initiating identity before
        // displaying the editor. Do not implicitly use a previous room.
        let desk = self.shown.clone();
        let seen = Observation::capture(&desk);
        let conv = desk.conversation_id();
        #[cfg(feature = "inbox")]
        let load_mail = self.room.visible_env(&desk).is_none();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let env = desk.environment_if_current().ok()??;
                    #[cfg(feature = "inbox")]
                    let mail = load_mail.then(|| MailState::load(&desk, &env));
                    #[cfg(not(feature = "inbox"))]
                    let mail = ();
                    Some((env, mail))
                })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                if !app.can_extract_note(cx)
                    || !seen.is_current(&app.shown)
                    || app.shown.conversation_id() != conv
                    || !still_visible(app)
                {
                    return;
                }
                let (env, _mail) = match result {
                    Some((env, mail))
                        if env.editable
                            && env.date == app.shown.view.date
                            && env.cursor == app.shown.view.cursor =>
                    {
                        (env, mail)
                    }
                    _ => {
                        app.error = Some("当前范围或权限有变化。请刷新后重新选择摘录。".into());
                        cx.notify();
                        return;
                    }
                };
                let target = directory::label(&env, app.shown.scope);
                if app.room.visible_env(&app.shown).is_none() {
                    app.room.accept_inventory(&app.shown, env);
                    #[cfg(feature = "inbox")]
                    if let Some((_, sources)) = _mail {
                        app.update_inbox(sources);
                    }
                }
                if app.materials.open {
                    app.close_context_sheet(w, cx);
                }
                app.open_room_tab(Tab::Journal, w, cx);
                if app.page != Page::Scopes {
                    return;
                }
                let id = Id::new_v4();
                app.edit_object(Operation::Note(id), w, cx);
                let Some(edit) = &mut app.room.editor else {
                    return;
                };
                if !matches!(edit.op,Operation::Note(key) if key==id) {
                    return;
                }
                edit.document = DocumentEdit::Raw;
                edit.excerpt_to = Some(target);
                edit.field.update(cx, |s, cx| {
                    s.set_value(draft.text, w, cx);
                    s.set_selected_range(draft.title, cx);
                    s.focus(w, cx);
                });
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
    fn only_the_selected_body_is_carried_and_title_is_editable() {
        let body = "  试音先于放映。\n\n    保留缩进\n\n~~~mermaid\nA-->B\n~~~\n";
        let draft = prepare("会话摘录", body).unwrap();
        assert_eq!(&draft.text[draft.title.clone()], "会话摘录");
        assert_eq!(draft.text.split_once("\n\n").unwrap().1, body);
        assert_eq!(draft.text, format!("# 会话摘录\n\n{body}"));
        assert!(prepare("会话摘录", "  \n").is_err());
        assert!(prepare("会话摘录", "hello\0bye").is_err());
        assert!(prepare("会话摘录", &"试".repeat(190_000)).is_err());
    }

    #[test]
    fn raw_attachments_cannot_break_out_of_their_code_block() {
        let text = "---\n![[观众]]\n~~~\n# 片尾\n~~~~~~\n";
        let code = literal(text);
        assert_eq!(
            code,
            "~~~~~~~text\n---\n![[观众]]\n~~~\n# 片尾\n~~~~~~\n~~~~~~~"
        );
        assert_eq!(literal("~~~"), "~~~~text\n~~~\n~~~~");
    }
}
