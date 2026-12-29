//! Resolve an explicit local file or clipboard selection.

use super::*;
use gpui_kit::Focusable;
use gpui_kit::{ExternalPaths, component::input::Paste};

enum Source {
    Picture(Vec<u8>),
    Text(String),
    Files(Vec<PathBuf>),
}

impl Source {
    fn load(self) -> Result<Vec<TurnAttachment>> {
        match self {
            Self::Picture(bytes) => Ok(vec![picture_data(&bytes)?]),
            Self::Text(body) => Ok(vec![TurnAttachment::text("剪贴板.txt", &body)?]),
            Self::Files(paths) => {
                ensure!((1..=4).contains(&paths.len()), "一次请选择 1 至 4 份文件");
                paths.iter().map(|path| load(path)).collect()
            }
        }
    }
}

pub(super) struct Pending {
    pub(super) key: Id,
    pub(super) recipient: Recipient,
}

impl Pending {
    pub(super) fn stays(&self, a: &Workbench) -> bool {
        !a.sending
            && !a.read_denied
            && a.offline.is_none()
            && a.page == Page::Chat
            && a.materials.open
            && self.recipient == Recipient::current(&a.shown)
            && a.materials.pending == Some(self.key)
    }
}

impl Workbench {
    pub(super) fn pick_snapshot(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Pending> {
        if self.page != Page::Chat
            || self.read_denied
            || self.sending
            || self.offline.is_some()
            || self.materials.pending.is_some()
        {
            return None;
        }
        if !self.materials.open {
            self.open_materials(w, cx);
        }
        let m = &mut self.materials;
        let recipient = Recipient::current(&self.shown);
        let denied = if self.shown.agent_name() == "local" {
            Some("先在输入框下方选择接收程序。本机记录不附文件。")
        } else if !self.shown.agent_access().focus {
            Some("当前接收方无权接收附件")
        } else if m.recipient.as_ref().is_some_and(|r| r != &recipient) {
            Some("请先核对并确认接收方")
        } else if m.files.len() >= 4 {
            Some("本轮最多四份文件，请先移除一份")
        } else {
            None
        };
        if let Some(message) = denied {
            m.warning = Some(message.into());
            cx.notify();
            return None;
        }
        let key = Id::new_v4();
        m.pending = Some(key);
        m.warning = None;
        cx.notify();
        Some(Pending { key, recipient })
    }

    pub(super) fn receive_files(
        &mut self,
        pending: Pending,
        result: Result<Vec<TurnAttachment>>,
        cx: &mut Context<Self>,
    ) {
        if !pending.stays(self) {
            if self.materials.pending == Some(pending.key) {
                self.materials.pending = None;
                self.materials.warning = Some("接收方已变化，未添加文件。".into());
                cx.notify();
            }
            return;
        }
        let m = &mut self.materials;
        m.pending = None;
        let result = result.and_then(|files| {
            if files.is_empty() {
                return Ok(());
            }
            let mut parts = m.files();
            for file in &files {
                ensure!(!parts.contains(file), "当前选择包含相同的文件，未重复添加");
                parts.push(file.clone());
            }
            self.shown.check_attachments(&parts)?;
            m.browser = None;
            m.recipient = Some(pending.recipient);
            let index = m.files.len();
            m.files.extend(files.into_iter().map(FilePart::new));
            m.preview = Some(m.files[index].key);
            m.filter = "已选";
            Ok(())
        });
        m.warning = result.err().map(|e| format!("未添加。{e}"));
        cx.notify();
    }

    fn read_snapshots(&mut self, source: Source, w: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.pick_snapshot(w, cx) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { source.load() }).await;
            let _ = this.update(cx, |app, cx| app.receive_files(pending, result, cx));
        })
        .detach();
    }

    pub(super) fn choose_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.pick_snapshot(w, cx) else {
            return;
        };
        let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("选取本轮文件".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = match picker.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => {
                    if !this
                        .read_with(cx, |app, _| pending.stays(app))
                        .unwrap_or(false)
                    {
                        let _ =
                            this.update(cx, |app, cx| app.receive_files(pending, Ok(vec![]), cx));
                        return;
                    }
                    cx.background_spawn(async move { Source::Files(paths).load() })
                        .await
                }
                Ok(Ok(_)) => Ok(vec![]),
                _ => Err(anyhow::anyhow!(
                    "无法打开文件选择器，可拖放到输入框或粘贴内容"
                )),
            };
            let _ = this.update(cx, |app, cx| app.receive_files(pending, result, cx));
        })
        .detach();
    }

    // Like e-tui input::paste_image, target only the visible conversation.
    // Ordinary text and composition remain with the original native editor.
    pub(super) fn paste_files(
        &mut self,
        button: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !button
            && (self.shown.agent_name() == "local"
                || self.sending
                || !self.input.focus_handle(cx).is_focused(w)
                || self.input.read(cx).is_composing())
        {
            return false;
        }
        let source = cx.read_from_clipboard().and_then(|item| {
            for entry in item.entries() {
                match entry {
                    ClipboardEntry::Image(image) => {
                        return Some(Source::Picture(image.bytes.clone()));
                    }
                    ClipboardEntry::ExternalPaths(paths) if !paths.paths().is_empty() => {
                        return Some(Source::Files(paths.paths().to_vec()));
                    }
                    _ => {}
                }
            }
            item.text()
                .filter(|t| button || t.len() > 4096)
                .map(Source::Text)
        });
        let Some(source) = source else {
            if button {
                self.materials.warning = Some("剪贴板里没有可添加的图片、文本或文件".into());
                cx.notify();
            }
            return false;
        };
        self.read_snapshots(source, w, cx);
        true
    }

    pub(in crate::desk::ui) fn file_gestures(&self, panel: Div, cx: &mut Context<Self>) -> Div {
        panel
            .capture_action(cx.listener(|app, _: &Paste, w, cx| {
                if app.paste_files(false, w, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_drop(cx.listener(|app, paths: &ExternalPaths, w, cx| {
                app.read_snapshots(Source::Files(paths.paths().to_vec()), w, cx);
                cx.stop_propagation();
            }))
    }
}
