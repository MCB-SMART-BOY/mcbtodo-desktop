//! Local, opt-in recovery for literal text. Independent from pending turns.
use super::*;
use anyhow::{Result, ensure};
use mcbtodo_client::model::WorkspacePaths;
use state::Key;
use std::{io::ErrorKind, path::PathBuf};

// Adapted from e-desktop/src/drafts.rs (Store::load/save, b5b6c93).
// Compare the original bounded bytes under WorkspacePaths' cross-process
// lock. A cleared slot contains no body. NUL is the opt-out tombstone,
// deliberately disjoint from every valid input.
const OFF: &str = "\0";

fn eligible(text: &str) -> bool {
    text.len() <= 4096 && !text.trim_start().starts_with('/') && !text.contains('\0')
}

fn checkpoint_text<'a>(history: &'a history::History, visible: &'a str) -> &'a str {
    // The timer can fire for the first time after a recall. Check the
    // unsent draft itself, never the displayed question or command.
    let text = history.draft_text(visible);
    if eligible(text) { text } else { "" }
}

fn restored_notice(desk: &Desk, text: &str) -> String {
    // Recovery is local and restores only text. Warn immediately if the
    // original work can no longer be verified. Recheck on actual dispatch.
    match handoff::check_reference(desk, text, desk.agent_access().focus) {
        Ok(()) => "只恢复了文字，请重新核对接收方与材料。".into(),
        Err(reason) => format!("只恢复了文字。{reason}"),
    }
}

struct Slot {
    paths: WorkspacePaths,
    file: PathBuf,
    known: Option<String>,
    claimed: bool,
}

impl Slot {
    fn open(paths: WorkspacePaths, key: Key) -> Result<Self> {
        let Key {
            root,
            epoch,
            user,
            session,
            scope,
            chat,
        } = key;
        let login = session
            .map(|v| v.simple().to_string())
            .unwrap_or_else(|| "local".into());
        let file = paths.state_dir().join(format!(
            "draft-v1-{}-{}-{}-{login}-{}-{}.txt",
            root.simple(),
            epoch.simple(),
            user.simple(),
            scope.simple(),
            chat.simple()
        ));
        let known = match paths.read_state_file(&file) {
            Ok(body) => {
                ensure!(body == OFF || eligible(&body), "草稿格式异常");
                Some(body)
            }
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == ErrorKind::NotFound) =>
            {
                None
            }
            Err(e) => return Err(e),
        };
        let claimed = known.as_deref() == Some("");
        Ok(Self {
            paths,
            file,
            known,
            claimed,
        })
    }
    fn enabled(&self) -> bool {
        self.known.as_deref().is_some_and(|text| text != OFF)
    }
    fn pending(&self) -> Option<&str> {
        self.known
            .as_deref()
            .filter(|s| !self.claimed && *s != OFF && !s.is_empty())
    }
    fn put(&mut self, text: &str) -> Result<()> {
        self.paths
            .compare_write_state(&self.file, self.known.as_deref(), text.as_bytes())?;
        self.known = Some(text.into());
        self.claimed = text != OFF;
        Ok(())
    }
    fn claim(&mut self) -> Result<()> {
        let text = self
            .pending()
            .ok_or_else(|| anyhow::anyhow!("没有待取草稿"))?;
        ensure!(
            text == self.paths.read_state_file(&self.file)?,
            "另一窗口已更新草稿"
        );
        self.claimed = true;
        Ok(())
    }
    fn enable(&mut self, text: &str) -> Result<()> {
        ensure!(
            !self.enabled() && eligible(text),
            "仅保留不超过 4096 字节的普通文字"
        );
        self.put(text)
    }
    fn record(&mut self, text: &str) -> Result<()> {
        ensure!(
            self.enabled() && self.claimed && eligible(text),
            "请先核对草稿"
        );
        if self.known.as_deref() != Some(text) {
            self.put(text)?;
        }
        Ok(())
    }
    fn disable(&mut self) -> Result<()> {
        self.put(OFF)
    }
}

#[derive(Default)]
pub(super) struct Recovery {
    loaded: bool,
    slot: Option<Slot>,
    start: bool,
    conflict: bool,
}

impl Recovery {
    fn read(&mut self, key: Key) {
        self.loaded = true;
        let home = std::env::home_dir();
        #[cfg(windows)]
        let home = home.and_then(|p| p.canonicalize().ok());
        self.slot = home.and_then(|p| Slot::open(WorkspacePaths::from_home(p), key).ok());
        self.conflict = false;
    }
    fn saved(&self, text: &str) -> bool {
        !self.conflict
            && self
                .slot
                .as_ref()
                .is_some_and(|s| s.claimed && s.known.as_deref() == Some(text))
    }
}

impl Workbench {
    pub(in crate::desk::ui::chat) fn open_checkpoint(&mut self, cx: &mut Context<Self>) {
        if self.read_denied || self.page != Page::Chat || self.offline.is_some() {
            return;
        }
        let key = Key::of(&self.shown);
        let recovery = &mut self.writing_mut().recovery;
        if !recovery.loaded {
            recovery.read(key);
        }
        if recovery.start && !self.sending {
            self.writing_mut().recovery.start = false;
            if self.shown.conversation_warning().is_none()
                && self
                    .shown
                    .conversations()
                    .first()
                    .is_some_and(|c| c.id == key.chat && c.updated != 0)
            {
                self.arm_draft(cx);
            } else {
                self.error = Some("未能保留这次空白会话，请先为会话命名。".into());
            }
        }
    }

    fn arm_draft(&mut self, cx: &mut Context<Self>) {
        let field = self.input.read(cx);
        let visible = field.value();
        let thread = self.writing_mut();
        let line = thread.history.draft_text(&visible);
        if field.is_composing() || !eligible(line) {
            self.error = Some("仅可保留普通文字，每份最多 4096 字节。".into());
            return;
        }
        if let Some(slot) = thread.recovery.slot.as_mut()
            && slot.enable(line).is_err()
        {
            self.checkpoint_warning();
        }
    }
    fn checkpoint_warning(&mut self) {
        self.writing_mut().recovery.conflict = true;
        self.error =
            Some("本机草稿另有更改或无法保存。输入仍在，请先复制，重新核对后再继续。".into());
    }

    pub(in crate::desk) fn flush_checkpoint(&mut self, cx: &mut Context<Self>) {
        let key = Key::of(&self.shown);
        let Some(thread) = self.chat_panels.composer.threads.get_mut(&key) else {
            return;
        };
        if self.read_denied
            || self.offline.is_some()
            || thread.recovery.conflict
            || !thread.recovery.slot.as_ref().is_some_and(|s| s.claimed)
        {
            return;
        }
        let field = self.input.read(cx);
        if field.is_composing() {
            return;
        }
        let visible = field.value();
        let text = checkpoint_text(&thread.history, &visible);
        if thread.recovery.saved(text) {
            return;
        }
        if let Some(slot) = thread.recovery.slot.as_mut()
            && slot.record(text).is_err()
        {
            self.checkpoint_warning();
        }
        cx.notify();
    }

    pub(in crate::desk) fn saved_input(&self, scope: Id, chat: Id, text: &str) -> bool {
        let key = Key {
            scope,
            chat,
            ..Key::of(&self.shown)
        };
        self.chat_panels
            .composer
            .threads
            .get(&key)
            .is_some_and(|t| t.recovery.saved(t.history.draft_text(text)))
    }

    fn restore_checkpoint(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_take_input(cx)
            || self.sending
            || self.routing_chat()
            || self.chat_share.is_some()
            || !self.materials.is_empty()
            || !self.input.read(cx).value().is_empty()
        {
            self.error = Some("请先处理当前输入和材料，原草稿会保留。".into());
            cx.notify();
            return;
        }
        let Some(slot) = self.writing_mut().recovery.slot.as_mut() else {
            return;
        };
        let Some(text) = slot.pending().map(str::to_owned) else {
            return;
        };
        if slot.claim().is_err() {
            self.checkpoint_warning();
            cx.notify();
            return;
        }
        self.dismiss_chat_controls(w, cx);
        self.draft = Some(DraftContext::new(&self.shown));
        self.input_version = self.input_version.wrapping_add(1);
        self.notice = Some(restored_notice(&self.shown, &text));
        self.input.update(cx, |s, cx| {
            let n = text.len();
            s.set_value(text, w, cx);
            s.set_selected_range(n..n, cx);
            s.focus(w, cx);
        });
        cx.notify();
    }

    pub(super) fn recovery_banner(&self, cx: &mut Context<Self>) -> Option<Div> {
        let recovery = &self.writing()?.recovery;
        let key = Key::of(&self.shown);
        if recovery.conflict {
            return Some(caption("本机草稿有变化，请从上下文重新核对。"));
        }
        let n = recovery.slot.as_ref()?.pending()?.chars().count();
        Some(
            row()
                .min_w_0()
                .flex_none()
                .child(
                    caption(format!("上次未发送 · {n} 字"))
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    control("resume-draft")
                        .text_color(rgb(colors().info))
                        .child("取回草稿")
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if key == Key::of(&app.shown) {
                                app.restore_checkpoint(w, cx);
                            }
                        })),
                ),
        )
    }

    pub(in crate::desk::ui::chat) fn checkpoint_control(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let thread = self.writing()?;
        let recovery = &thread.recovery;
        let key = Key::of(&self.shown);
        let problem = recovery.conflict || recovery.slot.is_none();
        let enabled = recovery.slot.as_ref().is_some_and(Slot::enabled);
        let pending = recovery.slot.as_ref().and_then(Slot::pending).is_some();
        let label = if problem {
            "重新核对"
        } else if enabled {
            "清除并停用"
        } else {
            "保留草稿"
        };
        let visible = self.input.read(cx).value();
        let detail = if problem {
            "无法同步，请先复制输入。"
        } else if pending {
            "上次的文字仍在。取回后才会继续保存。"
        } else if enabled && !eligible(thread.history.draft_text(&visible)) {
            "命令和过长输入只在当前窗口保留。"
        } else if thread.history.browsing(&visible) {
            "正在浏览历史。开启后保存翻阅前的普通草稿，修改文字后才保存新稿。"
        } else if enabled {
            "此会话的普通文字会定期保存在本机。"
        } else {
            "可在本机保留此会话的普通文字。工作、材料和待发不随草稿恢复。"
        };
        Some(
            column()
                .flex_none()
                .min_w_0()
                .gap_1()
                .child(
                    row()
                        .flex_none()
                        .child(caption("本机草稿").flex_1().truncate())
                        .child(control("draft-retain").child(label).on_click(cx.listener(
                            move |app, _, w, cx| {
                                if key != Key::of(&app.shown)
                                    || !app.can_take_input(cx)
                                    || app.routing_chat()
                                    || app.sending
                                {
                                    return;
                                }
                                if problem {
                                    app.writing_mut().recovery.read(key);
                                } else if enabled {
                                    if let Some(s) = app.writing_mut().recovery.slot.as_mut()
                                        && s.disable().is_err()
                                    {
                                        app.checkpoint_warning();
                                    }
                                } else if app.writing().is_some_and(|thread| {
                                    !eligible(
                                        thread.history.draft_text(&app.input.read(cx).value()),
                                    )
                                }) {
                                    app.error =
                                        Some("仅可保留普通文字，每份最多 4096 字节。".into());
                                } else if app
                                    .shown
                                    .conversations()
                                    .first()
                                    .is_some_and(|c| c.updated == 0)
                                {
                                    app.writing_mut().recovery.start = true;
                                    app.submit(
                                        Source::Button(DeskAction::ChatTitle("待续对话".into())),
                                        w,
                                        cx,
                                    );
                                } else {
                                    app.arm_draft(cx);
                                }
                                cx.notify();
                            },
                        ))),
                )
                .child(caption(detail).text_size(px(11.)).line_height(px(17.)))
                .children(self.recovery_banner(cx)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restoring_a_handoff_warns_even_before_attempting_to_send() {
        let desk = crate::desk::tests::desk();
        let ordinary = restored_notice(&desk, "确认是哪一场放映");
        assert!(ordinary.contains("重新核对接收方"));
        let handoff = restored_notice(
            &desk,
            "> 工作交接 · 已经移除   #abcdef12 · 修订 3\n> 已提交，待复核",
        );
        assert!(handoff.contains("恢复") && !handoff.contains("已经移除"));
        assert_ne!(ordinary, handoff);
    }

    #[test]
    fn recovery_never_crosses_principals_scopes_or_epochs() {
        let dir = tempfile::tempdir().unwrap();
        let paths = WorkspacePaths::from_home(dir.path().to_owned());
        let key = Key::of(&crate::desk::tests::desk());
        let load = |k| Slot::open(paths.clone(), k).unwrap();
        let mut original = load(key);
        assert!(!original.enabled());
        assert!(original.pending().is_none());
        original.enable("字幕\r\n提前 0.24 秒").unwrap();
        for k in [
            Key {
                root: Id::new_v4(),
                ..key
            },
            Key {
                epoch: Id::new_v4(),
                ..key
            },
            Key {
                user: Id::new_v4(),
                ..key
            },
            Key {
                session: Some(Id::new_v4()),
                ..key
            },
            Key {
                scope: Id::new_v4(),
                ..key
            },
            Key {
                chat: Id::new_v4(),
                ..key
            },
        ] {
            let file = load(k);
            assert!(!file.enabled() && file.pending().is_none());
        }
        let mut again = load(key);
        assert_eq!(again.pending(), Some("字幕\r\n提前 0.24 秒"));
        assert!(again.record("替换旧草稿").is_err());
        again.claim().unwrap();
        again.record("校对改版").unwrap();
        assert!(original.record("旧窗口").is_err());
        assert_eq!(load(key).pending(), Some("校对改版"));
        again.disable().unwrap();
        let after = load(key);
        assert!(!after.enabled() && after.pending().is_none());
    }

    #[test]
    fn checkpoint_tracks_the_unsent_text_even_before_the_first_timer_tick() {
        use history::{History, Snapshot};
        let dir = tempfile::tempdir().unwrap();
        let key = Key::of(&crate::desk::tests::desk());
        let load = || Slot::open(WorkspacePaths::from_home(dir.path().to_owned()), key).unwrap();
        let mut slot = load();
        slot.enable("").unwrap();
        let mut history = History::default();
        history.record(Snapshot::caret("/today".into(), 6));
        let draft = Snapshot::caret("**原稿**".into(), 2);
        assert_eq!(history.arrow(true, draft.clone(), false, true), Some(None));
        let recalled = history
            .arrow(true, draft.clone(), false, true)
            .unwrap()
            .unwrap();
        history.disarm();
        slot.record(checkpoint_text(&history, &recalled.text))
            .unwrap();
        assert_eq!(load().pending(), Some(draft.text.as_str()));
        slot.record(checkpoint_text(&history, "")).unwrap();
        assert!(load().pending().is_none());
        history.reset();
        slot.record(checkpoint_text(&history, "新稿")).unwrap();
        assert_eq!(load().pending(), Some("新稿"));
        assert_eq!(checkpoint_text(&history, &recalled.text), "");
    }

    #[test]
    fn a_cleared_prompt_does_not_resurface_and_commands_are_not_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let key = Key::of(&crate::desk::tests::desk());
        let load = || Slot::open(WorkspacePaths::from_home(dir.path().to_owned()), key).unwrap();
        let mut slot = load();
        slot.enable("普通提问").unwrap();
        slot.record("").unwrap();
        assert!(load().pending().is_none() && load().enabled());
        for unsafe_text in [
            " /ask --focus 核对",
            "/done",
            "/btw 机密",
            "a\0b",
            &"c".repeat(4097),
        ] {
            assert!(!eligible(unsafe_text));
            assert!(slot.record(unsafe_text).is_err());
        }
        let max = "x".repeat(4096);
        slot.record(&max).unwrap();
        assert_eq!(load().pending(), Some(max.as_str()));
        let mut resumed = load();
        slot.record("another window").unwrap();
        assert!(resumed.claim().is_err());
        assert!(resumed.disable().is_err());
        assert_eq!(load().pending(), Some("another window"));
    }
}
