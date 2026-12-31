//! Context-aware completions for the native editor. Suggestions can edit a draft
//! or open a picker. Only the normal submission path can dispatch a command.
use super::*;
use crate::desk::ui::materials::Recipient;
use gpui_kit::component::input::Rope;
use input::{Trigger, parse};
use std::borrow::Cow;
use std::cell::LazyCell;
use std::ops::Range;
mod input;
mod material;
use material::Probe;
mod prose;
mod provider;
mod syntax;
#[cfg(test)]
mod tests;
mod view;

#[derive(Default)]
pub(super) struct State {
    muted: Option<(u64, usize)>,
    material: material::Cache,
    explicit: bool,
    selected: Option<Item>,
    // The displayed item, not just its index. A directory or skill list
    // can be replaced by a deferred lookup between painting and key-down.
    painted: std::cell::RefCell<Option<Painted>>,
    // A fresh state is created for every edit, even without a menu.
    scroll: LazyCell<ScrollHandle>,
}

impl State {
    pub(super) fn note_edits(
        &self,
        event: &gpui_kit::component::input::InputEditsEvent,
        field: &TextareaState,
        version: u64,
    ) {
        if let [(edit, after)] = event.edits()
            && after.len() == field.text().len()
        {
            self.material.advance(
                version,
                field.display_map().version(),
                after.len(),
                edit.start_byte,
                edit.old_end_byte,
                edit.new_end_byte,
            );
        } else {
            self.material.clear();
        }
    }

    fn position(&self, rows: &[Item]) -> Option<usize> {
        match self.selected.as_ref() {
            Some(chosen) => rows.iter().position(|item| item == chosen),
            None => (!rows.is_empty()).then_some(0),
        }
    }
}

struct Painted {
    version: u64,
    caret: usize,
    recipient: std::rc::Rc<Recipient>,
    item: Item,
    enter: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Action {
    Insert {
        range: Range<usize>,
        value: String,
        cursor: usize,
    },
    Mention {
        sigil: char,
        key: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    title: String,
    detail: String,
    action: Action,
}
impl Item {
    fn edit(
        title: impl Into<String>,
        detail: impl Into<String>,
        range: Range<usize>,
        value: impl Into<String>,
        cursor: usize,
    ) -> Self {
        Self {
            title: title.into(),
            detail: detail.into(),
            action: Action::Insert {
                range,
                value: value.into(),
                cursor,
            },
        }
    }
}

#[derive(Default)]
struct Menu {
    rows: Vec<Item>,
    hint: Option<String>,
    // Plain text, history and Markdown never take Enter away from the editor.
    enter: bool,
    passive: bool,
}

pub(in crate::desk::ui::chat) fn commands(prefix: &str) -> Vec<(&'static str, &'static str)> {
    let Some(query) = prefix.trim_start().strip_prefix('/') else {
        return vec![];
    };
    if query.contains(char::is_whitespace) || query.len() > 80 {
        return vec![];
    }
    let raw = query;
    let query = query.to_ascii_lowercase();
    let mut found = Vec::new();
    for &(name, meaning) in PROMPTS {
        let key = &name[1..];
        if key == raw {
            return vec![];
        }
        let synonyms = match key.trim_end() {
            "time" => "日程排期改期时段时间",
            "today" => "今天今日当日日程",
            "due" => "截止期限",
            "focus" => "当前任务工作定位",
            "scope" => "范围项目目录",
            "agent" => "程序代理接收方切换",
            "switch" => "会话对话切换",
            "chat-new" => "新建会话新对话",
            "fork" => "分支复制聊天",
            "attach" => "文件资料文档附件引用材料",
            "done" => "完成结束任务",
            "day" => "日期日历",
            "review" => "审阅复核",
            "add" => "创建新建待办任务",
            "next" => "下一步推荐",
            "model" => "模型服务供应商",
            "skills" => "技能",
            "usage" => "用量统计耗时",
            "help" => "帮助命令",
            _ => "",
        };
        let score = if key.starts_with(&query) {
            0
        } else if query.is_ascii() && query.len() < 3 {
            // Short keys are prefixes. An unavailable /ag must not select /usage.
            continue;
        } else if synonyms.contains(&query) {
            1
        } else if key.contains(&query) || meaning.to_ascii_lowercase().contains(&query) {
            2
        } else {
            let mut chars = key.chars();
            if query.len() < 2 || !query.chars().all(|c| chars.any(|d| c == d)) {
                continue;
            }
            3
        };
        found.push((score, name, meaning));
    }
    found.sort_by_key(|x| x.0);
    found
        .into_iter()
        .map(|(_, key, label)| (key, label))
        .collect()
}

pub(super) fn draft_text(text: &Rope) -> Cow<'_, str> {
    text.as_str()
        .map_or_else(|| Cow::Owned(text.to_string()), Cow::Borrowed)
}

impl Workbench {
    pub(super) fn prepare_suggestions(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.chat_panels.composer.suggest;
        *state = State {
            material: std::mem::take(&mut state.material),
            ..Default::default()
        };
        let field = self.input.read(cx);
        let caret = field.cursor();
        // Budget reconciliation is independent of IME and suggestion eligibility.
        if self.error.is_some() {
            self.materials
                .reconcile_limit(&draft_text(field.text()), &mut self.error);
        }
        if field.is_composing()
            || self.sending
            || self.page != Page::Chat
            || self.materials.open
            || !input::may_prepare(field.text(), caret)
        {
            state.material.clear();
            return;
        }
        if let Probe::Query(query) = state.material.probe(
            field.text(),
            caret,
            self.input_version,
            field.display_map().version(),
        ) {
            self.prepare_mentions(&query, w, cx);
        }
    }

    pub(in crate::desk::ui) fn replace_mention(
        &mut self,
        sigil: char,
        version: u64,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.input_version != version
            || self.page != Page::Chat
            || self.read_denied
            || self.sending
        {
            return false;
        }
        let field = self.input.read(cx);
        if field.is_composing()
            || !field.is_editable()
            || field.selections().len() != 1
            || !field.selected_range().is_empty()
        {
            return false;
        }
        let caret = field.cursor();
        let range = if sigil == '@' {
            let Probe::Query(query) = self.chat_panels.composer.suggest.material.probe(
                field.text(),
                caret,
                version,
                field.display_map().version(),
            ) else {
                return false;
            };
            caret - query.len() - 1..caret
        } else {
            let current = draft_text(field.text());
            let Some(m) = parse(&current, caret).filter(|t| t.trigger == Trigger::Mention(sigil))
            else {
                return false;
            };
            m.range
        };
        let next = range.start + text.len();
        self.input.update(cx, |s, cx| {
            s.set_selected_range(range, cx);
            s.replace(text.to_owned(), w, cx);
            s.set_selected_range(next..next, cx);
            w.notify_text_input_changed(&s.focus_handle(cx));
        });
        cx.notify();
        true
    }
    pub(in crate::desk::ui) fn clear_mention(
        &mut self,
        sigil: char,
        version: u64,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.replace_mention(sigil, version, "", w, cx)
    }

    fn mention_rows(&self, sigil: char, query: &str) -> Vec<Item> {
        self.mentions(sigil, query)
            .into_iter()
            .map(|i| Item {
                title: i.title,
                detail: i.detail,
                action: Action::Mention { sigil, key: i.key },
            })
            .collect()
    }

    fn options_for(&self, text: &str, caret: usize) -> Menu {
        let Some(token) = parse(text, caret) else {
            return self.writing_suggestions(text, caret);
        };
        let mut list = Menu {
            enter: true,
            ..Default::default()
        };
        let remote = self.remote_options(&token, text);
        let range = token.range;
        match token.trigger {
            Trigger::Command => {
                for (name, meaning) in commands(token.query) {
                    let value = if text[range.end..].starts_with(char::is_whitespace) {
                        name.trim_end()
                    } else {
                        name
                    };
                    list.rows.push(Item::edit(
                        name.trim_end(),
                        meaning,
                        range.clone(),
                        value,
                        value.len(),
                    ));
                }
            }
            Trigger::Argument(cmd) => {
                if PROMPTS.iter().any(|p| p.0.trim_end() == cmd) {
                    let (items, hint) = self.argument_choices(cmd, token.query);
                    list.hint = hint;
                    for i in items {
                        let cursor = i.insert.len();
                        list.rows.push(Item::edit(
                            i.label,
                            i.detail,
                            range.clone(),
                            i.insert,
                            cursor,
                        ));
                    }
                }
            }
            Trigger::Mention(sigil) => {
                list.rows = self.mention_rows(sigil, token.query);
                if sigil == '$'
                    && list.rows.is_empty()
                    && token.query.is_empty()
                    && cfg!(all(feature = "team", target_os = "linux"))
                {
                    list.hint = Some("请先选择可使用技能的 Agent，再输入 $ 搜索技能".into());
                }
            }
        }
        if let Some(options) = remote {
            options.extend(&mut list);
        }
        list
    }

    fn writing_suggestions(&self, text: &str, caret: usize) -> Menu {
        let explicit = self.chat_panels.composer.suggest.explicit;
        let mut rows = syntax::suggestions(text, caret);
        let pending = self
            .last_turn
            .as_ref()
            .is_some_and(|turn| turn.needs_check());
        let context = LazyCell::new(|| prose::Context {
            local: self.shown.agent_name() == "local",
            work: self.chat_share.is_some() && !self.attachment_is_stale(),
            materials: !self.materials.is_empty() && self.permits_material(),
            reply: !pending
                && self.shown.messages.last().is_some_and(|m| {
                    !m.user
                        && m.actor.as_deref() == Some(self.shown.agent_name())
                        && !m.text.trim().is_empty()
                        && m.tools.is_empty()
                }),
        });
        if rows.is_empty()
            && text.len() < input::HISTORY_LIMIT
            && caret == text.len()
            && !text.trim_start().starts_with(['/', '>'])
        {
            if !pending
                && let Some(thread) = self.writing()
                && let Some(history) = thread.history.continuation(text)
                && thread.recalled_from.as_ref() == Some(&Recipient::current(&self.shown))
                && self.unadorned()
            {
                let rest = &history[caret..];
                rows.push(Item::edit(
                    history,
                    "本次会话的输入",
                    caret..caret,
                    rest,
                    rest.len(),
                ));
            } else if text.len() <= prose::PHRASE_LIMIT
                && let Some(rest) = context.continue_phrase(text)
            {
                rows.push(Item::edit("续写", rest, caret..caret, rest, rest.len()));
            }
        }
        if explicit
            && rows.is_empty()
            && !text.trim_start().starts_with('/')
            && !input::in_block(&text[..caret])
        {
            rows = context.choices(caret);
        }
        Menu {
            passive: rows.len() == 1 && !explicit,
            rows,
            ..Default::default()
        }
    }

    fn suggestion_menu(&self, cx: &App) -> Option<Menu> {
        let field = self.input.read(cx);
        if !self.can_take_input(cx)
            || self.parked()
            || self.sending
            || self.materials.open
            || !field.is_editable()
            || field.selections().len() != 1
            || !field.selected_range().is_empty()
            || self.chat_panels.composer.suggest.muted == Some((self.input_version, field.cursor()))
        {
            return None;
        }
        let caret = field.cursor();
        let state = &self.chat_panels.composer.suggest;
        if !state.explicit && !input::automatic(field.text(), caret) {
            return None;
        }
        if let Some(text) = field.text().as_str() {
            let menu = self.options_for(text, caret);
            return (!menu.rows.is_empty() || menu.hint.is_some()).then_some(menu);
        }
        match state.material.probe(
            field.text(),
            caret,
            self.input_version,
            field.display_map().version(),
        ) {
            Probe::Query(query) => {
                let rows = self.mention_rows('@', &query);
                return (!rows.is_empty()).then_some(Menu {
                    rows,
                    enter: true,
                    ..Default::default()
                });
            }
            Probe::Suppressed if !state.explicit => return None,
            _ => {}
        }
        let menu = self.options_for(&draft_text(field.text()), caret);
        (!menu.rows.is_empty() || menu.hint.is_some()).then_some(menu)
    }
    pub(in crate::desk::ui::chat) fn dismiss_suggestions(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.input.focus_handle(cx).is_focused(w) || self.suggestion_menu(cx).is_none() {
            return false;
        }
        self.chat_panels.composer.suggest.painted.take();
        self.chat_panels.composer.suggest.muted =
            Some((self.input_version, self.input.read(cx).cursor()));
        cx.notify();
        true
    }
    pub(super) fn toggle_suggestions(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.input.focus_handle(cx).is_focused(w) || !self.can_take_input(cx) || self.sending {
            return;
        }
        if self.chat_panels.composer.suggest.explicit && self.dismiss_suggestions(w, cx) {
            return;
        }
        self.chat_panels.composer.suggest = State {
            explicit: true,
            ..Default::default()
        };
        cx.notify();
    }
    pub(super) fn step_suggestions(&mut self, up: bool, cx: &mut Context<Self>) -> bool {
        let Some(m) = self
            .suggestion_menu(cx)
            .filter(|m| !m.rows.is_empty() && !m.passive)
        else {
            return false;
        };
        let state = &mut self.chat_panels.composer.suggest;
        let n = m.rows.len();
        let index = match state.position(&m.rows) {
            Some(pos) => (pos + if up { n - 1 } else { 1 }) % n,
            None if up => n - 1,
            None => 0,
        };
        state.selected = Some(m.rows[index].clone());
        state.painted.replace(Some(Painted {
            version: self.input_version,
            caret: self.input.read(cx).cursor(),
            recipient: std::rc::Rc::new(Recipient::current(&self.shown)),
            item: m.rows[index].clone(),
            enter: m.enter,
        }));
        state.scroll.scroll_to_item(index);
        cx.notify();
        true
    }
    /// A button labelled "execute" must not dispatch an unfinished slash
    /// command when the editor is showing a choice between two destinations.
    pub(super) fn filling_command(&self, text: &str, w: &Window, cx: &App) -> bool {
        let head = text.trim_start();
        head.starts_with('/')
            && !head.contains(char::is_whitespace)
            && !PROMPTS.iter().any(|p| p.0.trim_end() == head)
            && self.input.focus_handle(cx).is_focused(w)
            && self
                .chat_panels
                .composer
                .suggest
                .painted
                .borrow()
                .as_ref()
                .is_some_and(|row| {
                    row.enter
                        && row.version == self.input_version
                        && row.caret == self.input.read(cx).cursor()
                })
    }

    pub(super) fn complete_selected(
        &mut self,
        enter: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.input.focus_handle(cx).is_focused(w) || self.chat_drawer(w).is_some() {
            return false;
        }
        let mode = &self.chat_panels.composer.suggest;
        let field = self.input.read(cx);
        if !self.can_take_input(cx)
            || !field.is_editable()
            || field.selections().len() != 1
            || !field.selected_range().is_empty()
        {
            return false;
        }
        let menu = self.suggestion_menu(cx);
        let Some(seen) = mode.painted.take().filter(|p| {
            p.version == self.input_version && p.caret == field.cursor() && (!enter || p.enter)
        }) else {
            // A key can arrive before the first paint after typing. Do not
            // submit a half-written command or guess the first attachment.
            let refresh = menu.is_some_and(|m| !m.rows.is_empty() && (!enter || m.enter));
            if refresh {
                let state = &mut self.chat_panels.composer.suggest;
                state.selected = None;
                state.scroll.scroll_to_item(0);
                cx.notify();
            }
            return refresh;
        };
        if *seen.recipient == Recipient::current(&self.shown)
            && menu.is_some_and(|m| m.rows.contains(&seen.item))
        {
            self.take_suggestion(seen.item.action, w, cx);
        } else {
            self.chat_panels.composer.suggest = State::default();
            cx.notify();
        }
        true
    }
    fn take_suggestion(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Mention { sigil, key } => {
                let version = self.input_version;
                if self.choose_mention(sigil, &key, w, cx) {
                    self.clear_mention(sigil, version, w, cx);
                }
            }
            Action::Insert {
                range,
                value,
                cursor,
            } => {
                let next = range.start + cursor;
                self.input.update(cx, |s, cx| {
                    s.set_selected_range(range, cx);
                    s.replace(value, w, cx);
                    s.set_selected_range(next..next, cx);
                    w.notify_text_input_changed(&s.focus_handle(cx));
                    s.focus(w, cx);
                });
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod bench;
