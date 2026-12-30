//! Argument hints from the current window's authorized snapshot. Input remains
//! editable and the SDK validates the complete command again when submitted.
use super::*;
use crate::search::Query;
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;
#[cfg(test)]
mod tests;
mod times;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) insert: String,
    pub(super) label: String,
    pub(super) detail: String,
}
impl Entry {
    fn new(value: impl ToString, label: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            insert: value.to_string(),
            label: label.into(),
            detail: detail.into(),
        }
    }
}
type Choices = (Vec<Entry>, Option<String>);
fn hint(text: impl Into<String>) -> Choices {
    (vec![], Some(text.into()))
}

// Keep only the best twelve matches. Ties preserve SDK order. A displayed
// number can narrow the search even for /focus, which needs a UUID or title.
const LIMIT: usize = 12;
// Match literal fragments, including adjacent Latin and Chinese text.
// Every fragment must occur, unlike natural-language workspace search.
fn fold(s: &str) -> String {
    s.nfkc().flat_map(char::to_lowercase).collect()
}
fn fragments(raw: &str) -> Vec<String> {
    let mut terms = Vec::new();
    for word in fold(raw).split_whitespace() {
        let mut start = 0;
        let mut prev = None;
        for (i, c) in word.char_indices() {
            if prev.is_some_and(|p: char| {
                p.is_alphanumeric() && c.is_alphanumeric() && p.is_ascii() != c.is_ascii()
            }) {
                terms.push(word[start..i].to_owned());
                start = i;
            }
            prev = Some(c);
        }
        terms.push(word[start..].to_owned());
    }
    terms
}
struct Matches<'a> {
    raw: &'a str,
    query: Query,
    terms: Vec<String>,
    limit: usize,
    ordinal: Option<usize>,
    best: Vec<(u8, Entry)>,
    complete: bool,
}
impl<'a> Matches<'a> {
    fn new(raw: &'a str) -> Self {
        Self {
            raw,
            query: Query::new(raw),
            terms: fragments(raw),
            limit: LIMIT,
            ordinal: raw.trim_start_matches('#').parse().ok(),
            best: vec![],
            complete: false,
        }
    }
    fn add(&mut self, n: usize, e: Entry) {
        if !self.raw.is_empty() && e.insert == self.raw {
            self.complete = true;
            return;
        }
        let rank = if self.query.is_empty() || n > 0 && self.ordinal == Some(n) {
            0
        } else {
            let score = if let Ok(id) = e.insert.parse::<Id>() {
                self.query
                    .rank(id, &e.label)
                    .or_else(|| e.insert.starts_with(self.raw).then_some(2))
            } else {
                self.query
                    .title(&e.label)
                    .or_else(|| self.query.title(&e.insert))
            };
            // Do not expand command arguments into unrelated single words.
            let Some(rank) = score
                .filter(|r| *r <= 4)
                .or_else(|| {
                    if self.terms.len() < 2 {
                        return None;
                    }
                    // Don't satisfy a missing title fragment with an
                    // unrelated UUID digit or conversation count.
                    [&e.label, &e.detail]
                        .into_iter()
                        .any(|value| {
                            let text = fold(value);
                            self.terms.iter().all(|term| text.contains(term))
                        })
                        .then_some(5)
                })
                .or_else(|| {
                    self.query
                        .title(&e.detail)
                        .filter(|r| *r <= 3)
                        .map(|r| r + 4)
                })
            else {
                return;
            };
            rank + 1
        };
        let at = self.best.partition_point(|(r, _)| *r <= rank);
        if at < self.limit && !self.best.iter().any(|(_, row)| row.insert == e.insert) {
            self.best.insert(at, (rank, e));
            self.best.truncate(self.limit);
        }
    }
    fn finish(self, guide: &str, empty: &str) -> Choices {
        if self.complete {
            return Choices::default();
        }
        let message = if self.best.is_empty() { empty } else { guide };
        (
            self.best.into_iter().map(|(_, e)| e).collect(),
            (!message.is_empty()).then(|| message.into()),
        )
    }
}

// SDK parses UUIDs before names or numbers. A bare number is a
// destination for scope/switch/plan, but only a search shortcut for focus.
fn numbered(arg: &str, len: usize, invalid: &str) -> Option<Choices> {
    if arg.parse::<Id>().is_ok() {
        return Some(Choices::default());
    }
    let n = arg.parse::<usize>().ok()?;
    Some(if (1..=len).contains(&n) {
        Choices::default()
    } else {
        hint(invalid)
    })
}
fn work(desk: &Desk, arg: &str) -> Choices {
    if arg.parse::<Id>().is_ok() {
        return Choices::default();
    }
    let exact = desk
        .view
        .rows
        .iter()
        .filter(|r| !r.item.inbox && r.item.title == arg)
        .take(2)
        .count();
    if !arg.is_empty() && exact == 1 {
        return Choices::default();
    }
    let mut list = Matches::new(if exact > 1 { "" } else { arg });
    for (i, r) in desk.view.rows.iter().enumerate() {
        if r.item.inbox || (exact > 1 && r.item.title != arg) {
            continue;
        }
        let n = i + 1;
        let id = r.item.id;
        let title = crate::reading::plain(&r.item.title);
        let current = if desk.focus == Some(id) {
            "当前 · "
        } else {
            ""
        };
        list.add(n, Entry::new(id, title, format!("{current}#{n} · {id}")));
        if list.complete || (arg.is_empty() && list.best.len() == LIMIT) {
            break;
        }
    }
    list.finish(
        if exact > 1 {
            "有同名工作，请按序号核对并选择 UUID"
        } else {
            "可按标题或序号查找，选中后填入工作 UUID"
        },
        "未找到工作。可输入当前范围的工作标题或 UUID",
    )
}

fn scopes(desk: &Desk, arg: &str) -> Choices {
    if let Some(result) = numbered(
        arg,
        desk.scopes.len(),
        "范围序号从 1 开始，请用 /scope 查看列表",
    ) {
        return result;
    }
    let exact = desk.scopes.iter().filter(|s| s.name == arg).take(2).count();
    if !arg.is_empty() && exact == 1 {
        return Choices::default();
    }
    // Avoid a linear SDK lookup per ancestor per row.
    let index: HashMap<_, _> = desk.scopes.iter().map(|s| (s.id, s)).collect();
    let mut list = Matches::new(arg);
    for (i, s) in desk.scopes.iter().enumerate() {
        let n = i + 1;
        if exact > 1 && s.name != arg {
            continue;
        }
        let mut path = vec![s.name.as_str()];
        let mut parent = s.home;
        while let Some(p) = parent.and_then(|id| index.get(&id)) {
            if path.len() >= index.len() {
                break;
            }
            path.push(&p.name);
            parent = p.home;
        }
        path.reverse();
        let current = if s.id == desk.scope { "当前 · " } else { "" };
        list.add(
            n,
            Entry::new(
                s.id,
                s.name.clone(),
                format!("{current}#{n} · {}", path.join(" / ")),
            ),
        );
        if list.complete || (arg.is_empty() && list.best.len() == LIMIT) {
            break;
        }
    }
    list.finish(
        if exact > 1 {
            "有同名范围，请按路径和序号选择"
        } else {
            "范围序号、唯一名称或 UUID"
        },
        "未找到可见范围。可用 /scope 查看范围序号",
    )
}

fn title(arg: &str) -> Choices {
    if arg.chars().count() > 80 || arg.chars().any(char::is_control) {
        hint("标题最多 80 字，不能含换行或控制字符")
    } else {
        Choices::default()
    }
}

fn branch(desk: &Desk, arg: &str) -> Choices {
    if desk.agent_running() || desk.confirm || desk.drafting() {
        return hint("请先处理当前请求或草案");
    }
    if desk.messages.is_empty() || desk.conversation_warning().is_some() {
        return hint("请从已保存的会话记录创建分支");
    }
    let (point, name) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
    let number = point.parse::<usize>().ok();
    let mut list = Matches::new(point);
    let messages = &desk.messages;
    let pending = desk.interrupted_prompt().is_some();
    if !pending && messages.last().is_some_and(|m| !m.user) {
        if number == Some(messages.len() + 1) {
            return title(name.trim());
        }
        list.add(
            0,
            Entry::new("end", "保留已确认的全部记录", "end · 可追加分支标题"),
        );
    }
    for (i, m) in messages.iter().enumerate().rev() {
        if m.user
            && (i == 0 || !messages[i - 1].user)
            && (!pending || i <= messages.len().saturating_sub(2))
        {
            if number == Some(i + 1) {
                return title(name.trim());
            }
            list.add(
                i + 1,
                Entry::new(
                    i + 1,
                    format!("第 {} 条消息（提问）之前", i + 1),
                    format!("保留前 {i} 条记录"),
                ),
            );
        }
    }
    if list.complete {
        return title(name.trim());
    }
    if number.is_some() {
        return hint("请输入提问的消息序号，或用 end 保留已确认的全文");
    }
    if !name.trim().is_empty() {
        return hint("请在标题前输入提问的消息序号或 end");
    }
    list.finish(
        "输入提问的消息序号，可在空格后加标题",
        "请选择完整轮次的分支点。未确认的末轮不能保留",
    )
}

#[cfg(target_os = "linux")]
fn shares(arg: &str) -> bool {
    arg.starts_with("--f")
        && ("--focus".starts_with(arg) || arg.split_whitespace().next() == Some("--focus"))
}

#[cfg(target_os = "linux")]
fn ask(arg: &str, blocked: Option<&str>, selected: bool) -> Choices {
    if let Some(reason) = blocked {
        return hint(reason);
    }
    if arg.is_empty() {
        return hint("输入问题，默认不附带工作和日期");
    }
    if shares(arg) && !selected {
        return hint("请先用 /focus 选择当前范围的工作");
    }
    if arg.starts_with("--f") && "--focus".starts_with(arg) && arg != "--focus" {
        return (
            vec![Entry::new(
                "--focus ",
                "--focus",
                "随问题附上当前工作和日期",
            )],
            None,
        );
    }
    if arg == "--focus" {
        return hint("请在 --focus 后输入问题，将附上当前工作和日期");
    }
    Choices::default()
}

fn sessions(arg: &str, chats: Vec<Conversation>, len: usize, omit: impl Fn(Id) -> bool) -> Choices {
    let mut list = Matches::new(arg);
    if let Some(result) = numbered(arg, len, "请用 /sessions 核对序号，或输入会话 UUID")
    {
        return result;
    }
    for (i, s) in chats.into_iter().enumerate() {
        if omit(s.id) {
            continue;
        }
        // Parked tabs may not have a numbered record in this snapshot yet.
        let n = if i < len { i + 1 } else { 0 };
        let prefix = if n > 0 {
            format!("#{n}")
        } else {
            s.id.to_string()
        };
        list.add(
            n,
            Entry::new(s.id, s.title, format!("{prefix} · {} 条消息", s.count)),
        );
    }
    list.finish(
        "按标题查找，或输入 /sessions 中的序号或会话 UUID",
        "未匹配到其他可见会话，请换关键词或用 /sessions 核对序号",
    )
}

#[cfg(target_os = "linux")]
fn programs(desk: &Desk, kit: &AgentKit, terminal: bool, arg: &str) -> Choices {
    if desk.agent_running() {
        return hint("请先停止当前回复");
    }
    // The native model picker validates service IDs and endpoints. Avoid
    // writing private addresses or flags that change defaults into the draft.
    if !terminal && arg.contains(char::is_whitespace) {
        return hint("切换模型或服务请用会话的模型菜单，输入框只补全程序名");
    }
    let mut list = Matches::new(arg);
    list.limit = kit.programs.len() + 1;
    if terminal {
        if !desk.can_select_project_agent() {
            return hint("只有本机库主可打开独立终端");
        }
        for p in kit.programs.iter().filter(|p| p.protocol == "tui") {
            list.add(
                0,
                Entry::new(
                    &p.name,
                    p.name.clone(),
                    format!("{} · 独立终端 · 本机账号 · 不传入工作内容", p.name),
                ),
            );
        }
    } else {
        list.add(
            0,
            Entry::new("local", agent_label("local"), "local · 仅本地记录"),
        );
        for p in kit.recipients() {
            let mode = if desk.agent_name() == p.name && desk.agent_project().is_none() {
                "当前"
            } else {
                "受限连接"
            };
            list.add(
                0,
                Entry::new(
                    &p.name,
                    agent_label(&p.name),
                    if p.name == p.protocol {
                        format!("{} · {mode}", p.name)
                    } else {
                        format!("{} · {} · {mode}", p.name, p.protocol)
                    },
                ),
            );
        }
    }
    if terminal {
        list.finish(
            "输入独立终端名称，使用本机账号",
            "未匹配到独立终端，请用 /agent-tui 核对名称",
        )
    } else {
        list.finish(
            "输入程序名，独立终端请用 /agent-tui",
            "未匹配到对话程序，请用 /model 核对配置或用 /agent local 切回本机记录",
        )
    }
}

impl Workbench {
    pub(super) fn argument_choices(&self, cmd: &str, arg: &str) -> Choices {
        if self.read_denied || self.offline.is_some() || self.reconnect {
            return Choices::default();
        }
        let desk = &self.shown;
        let arg = arg.trim();
        match cmd {
            "/focus" => work(desk, arg),
            "/scope" => scopes(desk, arg),
            "/switch" => sessions(arg, self.chat_catalog(), desk.conversations().len(), |id| {
                id == desk.conversation_id() || self.chat_mark(id).hidden
            }),
            "/fork" => branch(desk, arg),
            "/plan" => {
                if let Some(result) =
                    numbered(arg, desk.plans.len(), "请核对计划序号，留空取最新计划")
                {
                    return result;
                }
                let mut list = Matches::new(arg);
                for (i, p) in desk.plans.iter().enumerate() {
                    let n = i + 1;
                    list.add(
                        n,
                        Entry::new(
                            p.id,
                            format!("#{n} · {}", plan_status(p.status, false)),
                            p.id.to_string(),
                        ),
                    );
                }
                list.finish(
                    "计划序号或 UUID，留空取最新计划",
                    "未找到可见计划。请核对序号或 UUID",
                )
            }
            #[cfg(target_os = "linux")]
            "/agent" | "/agent-tui" => programs(desk, &self.agents, cmd == "/agent-tui", arg),
            #[cfg(target_os = "linux")]
            "/ask" => {
                if desk.agent_name() == "local" {
                    return hint("请先用 /agent 选择程序，本机记录不发送问题");
                }
                if desk.agent_project().is_some() && !desk.agent_access().tools {
                    return hint("已关闭工具，请先核对项目权限");
                }
                ask(
                    arg,
                    desk.agent_access().blocked(shares(arg)),
                    self.selected().is_some_and(|r| !r.item.inbox),
                )
            }
            #[cfg(target_os = "linux")]
            "/btw"
                if desk.agent_project().is_some()
                    || desk.active_service_id().is_none()
                    || desk.agent_access().blocked(true).is_some() =>
            {
                hint("旁问需要已保存的受限模型服务，请核对程序、模型与权限")
            }
            #[cfg(target_os = "linux")]
            "/btw"
                if arg.is_empty()
                    || arg.starts_with('/')
                    || arg.split_whitespace().next() == Some("--focus") =>
            {
                hint("请输入一段普通问题，不附工作、技能或材料")
            }
            "/earlier" if arg.len() > 512 => hint("检索往期文字的关键词最多 512 个 UTF-8 字节"),
            "/time" | "/due" | "/edit" | "/done"
                if self.selected().is_none_or(|r| r.item.inbox) =>
            {
                hint("请先用 /focus 选择当前范围的工作")
            }
            "/due" | "/day" => times::date(desk, cmd, arg),
            "/time" => times::schedule(
                desk,
                arg,
                self.preference_layers.hours(),
                chrono::Utc::now(),
            ),
            "/chat-title" if arg.is_empty() => hint("输入新的会话标题，最多 80 字"),
            "/chat-new" | "/chat-title" => title(arg),
            "/notes" if !arg.is_empty() && "off".starts_with(arg) && arg != "off" => (
                vec![Entry::new("off", "停止绑定范围说明", "仅影响新草案")],
                None,
            ),
            "/notes" if !arg.is_empty() && arg != "off" => {
                hint("用 /notes 查看范围说明，或用 /notes off 停止绑定")
            }
            #[cfg(target_os = "linux")]
            "/agent-cli" | "/agent-root" if !arg.is_empty() => {
                if !desk.is_owner()
                    || desk.session_id().is_some()
                    || desk.scope != desk.view.cursor.root
                {
                    hint("仅本机库主可在根范围修改，留空查看状态")
                } else if cmd == "/agent-cli" && !matches!(arg, "read" | "write" | "off") {
                    hint("留空查看状态，read 只读，write 逐次批准变更，off 关闭")
                } else if cmd == "/agent-root" && !matches!(arg, "trust" | "off") {
                    hint("留空查看状态，trust 信任根目录，off 关闭")
                } else {
                    Choices::default()
                }
            }
            "/add" | "/edit" if arg.is_empty() => hint("请输入工作标题"),
            "/today" | "/next" | "/why" | "/sessions" | "/whoami" | "/new" | "/cancel"
            | "/review" | "/help" | "/compact" | "/done" | "/clear" | "/unschedule" | "/undo"
            | "/redo" | "/confirm"
                if !arg.is_empty() =>
            {
                hint(format!("请直接输入 {cmd}，无需参数"))
            }
            _ => Choices::default(),
        }
    }
}
