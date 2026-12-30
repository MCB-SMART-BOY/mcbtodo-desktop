//! Prefer structured provider errors, with a bounded legacy SDK fallback.
//! Neither provider output nor free-form context is a user-facing diagnostic.
//! This is display state only: QuestionProgress still controls all recovery.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desk) enum Interruption {
    Reported,
    Missing,
    Launch,
    UnsafeInstall,
    Isolation,
    Project,
    ProviderUnknown,
    RateLimit,
    Quota,
    ContextWindow,
    Refusal,
    Service,
    Authentication,
    Model,
    Session,
    SessionExpired,
    Timeout,
    Stopped,
    InterruptConfirmed,
    InterruptUnconfirmed,
    HistoryUnconfirmed,
    WriteUnconfirmed,
    Denied,
    ServiceChanged,
    WorkspaceChanged,
    AccessChanged,
    Unapproved,
    ToolAccess,
    ToolOutcome,
    ToolDraft,
    ProgramExit,
    InputClosed,
    Incomplete,
    Protocol,
    Limit,
    Start,
    Connection,
    Unknown,
}

impl Interruption {
    fn native(code: &str) -> Self {
        match code {
            "unknown" => Self::ProviderUnknown,
            "auth" => Self::Authentication,
            "quota" => Self::Quota,
            "rate_limit" => Self::RateLimit,
            "context" => Self::ContextWindow,
            "refusal" => Self::Refusal,
            "service" => Self::Service,
            "timeout" => Self::Timeout,
            "cancelled" => Self::Stopped,
            "interrupt_confirmed" => Self::InterruptConfirmed,
            "interrupt_unconfirmed" => Self::InterruptUnconfirmed,
            "history_unconfirmed" => Self::HistoryUnconfirmed,
            "write_unconfirmed" => Self::WriteUnconfirmed,
            "session" => Self::Session,
            "session_expired" => Self::SessionExpired,
            "incomplete" => Self::Incomplete,
            "model" => Self::Model,
            "protocol" => Self::Protocol,
            _ => Self::Unknown,
        }
    }

    /// Only the SDK can tell us that no question was sent. Do not infer that
    /// from a process exiting or from text supplied by the program.
    pub(super) fn before_send(error: &anyhow::Error) -> Option<Self> {
        if crate::workspace_client::with_receipt(error, Some(QuestionProgress::Unknown)).is_some() {
            return None;
        }
        if let Some(code) = protocol::failure(error) {
            // A generic provider error does not imply an attempted send.
            return Some(match Self::native(code) {
                Self::Unknown => Self::Connection,
                why => why,
            });
        }
        match error.downcast_ref::<&'static str>().copied() {
            Some(
                "找不到 Agent 程序"
                | "找不到原生程序"
                | "未找到程序。请安装到 /usr/bin 或在 shell-agents.toml 配置，再重新选择。",
            ) => Some(Self::Missing),
            Some("无法启动 Agent" | "无法启动所选项目的本机 Agent" | "未连接 Agent") => {
                Some(Self::Launch)
            }
            Some(
                "Agent 程序或目录权限不安全"
                | "原生 Agent 必须安装到 /usr 下，启动参数由 mcbtodo 管理"
                | "已有登录只支持系统安装的原生程序",
            ) => Some(Self::UnsafeInstall),
            Some("请安装 bubblewrap 以启动独立的会话环境") => Some(Self::Isolation),
            _ => match Self::classify(error, false) {
                reason @ (Self::ServiceChanged
                | Self::Model
                | Self::Authentication
                | Self::Session
                | Self::ProviderUnknown
                | Self::Connection) => Some(reason),
                _ => None,
            },
        }
    }

    pub(super) fn classify(error: &anyhow::Error, project: bool) -> Self {
        // Typed permission, process, plan and workspace errors already have
        // a separate red message. Never relabel one as a model failure.
        if crate::workspace_client::with_receipt(error, Some(QuestionProgress::Unknown)).is_some() {
            return Self::Reported;
        }
        let native = protocol::failure(error).map(Self::native);
        // Project outputs may contain private information. Only trusted
        // transport receipts should replace the project-specific warning.
        if project
            && !matches!(
                native,
                Some(
                    Self::InterruptConfirmed
                        | Self::InterruptUnconfirmed
                        | Self::HistoryUnconfirmed
                        | Self::WriteUnconfirmed
                )
            )
        {
            return Self::Project;
        }
        if let Some(reason) = native {
            return reason;
        }
        // mcbtodo-client 0.16 uses static anyhow literals for these adapter
        // failures. Do not inspect stderr, stringify or match partial text.
        match error.downcast_ref::<&'static str>().copied() {
            Some("Codex 请求失败，请检查本机服务是否支持 Responses、工具和多条系统消息") => {
                Self::ProviderUnknown
            }
            Some("ACP 程序未登录，请在所选配置中完成授权") => Self::Authentication,
            Some("ACP 程序未找到所选模型，请检查提供方及模型名称" | "ACP 程序未确认所选模型") => {
                Self::Model
            }
            Some(
                "ACP 程序无法打开该会话，请检查配置目录，或新建对话"
                | "ACP 程序无法恢复此会话，请新建对话",
            ) => Self::Session,
            // Codex uses the same RPC error for setup and turn/start.
            // It does not establish that session recovery failed.
            Some(
                "Codex 没有启动本轮" | "Codex 无法初始化或恢复当前对话，请检查本机配置和历史记录",
            ) => Self::Start,
            Some(
                "Agent 配置已变化，请重新选择"
                | "程序配置已变化，请重新选择"
                | "模型或服务已变化，请重新选择"
                | "此服务已移除或地址已变化，请重新选择"
                | "本机服务地址已变化，请重新选择"
                | "OpenCode 模型或服务已变化，请重新选择",
            ) => Self::ServiceChanged,
            Some("工作区已变化，请重新核对") => Self::WorkspaceChanged,
            Some("本机 Agent 权限已变化，本轮已停止。已发出的内容和已运行的工具无法撤回。") => {
                Self::AccessChanged
            }
            Some("ACP 程序未经逐次审批即报告工具成功，请检查权限配置") => {
                Self::Unapproved
            }
            Some("Agent 异常退出，已丢弃回复") => Self::ProgramExit,
            Some("Agent 输入已关闭" | "Agent 提前关闭输入") => Self::InputClosed,
            Some(
                "Agent 缺少最终答复"
                | "Agent 未提供建议"
                | "Agent 回复包含不完整的 UTF-8"
                | "ACP 程序未完整结束本轮，没有生成草稿"
                | "Codex 返回了不完整的事件",
            ) => Self::Incomplete,
            Some(
                "无法识别 Agent 返回的数据"
                | "Agent 回复格式无效，请检查输出协议"
                | "Agent 在最终答复后继续输出"
                | "Agent 回复包含控制字符"
                | "纯文本 Agent 必须输出 UTF-8"
                | "Codex 增量输出无效"
                | "Codex 最终回复与流式输出不一致"
                | "Codex 应答与请求不匹配"
                | "ACP 应答与请求不匹配"
                | "ACP 没有返回有效结果"
                | "ACP RPC 格式无效"
                | "ACP 事件缺少必要信息"
                | "ACP 程序返回无效文本",
            ) => Self::Protocol,
            Some(
                "Agent 回复超过 64 KiB"
                | "回复超过 64 KiB"
                | "Agent 单条消息过大"
                | "本轮通信超过 16 MiB",
            ) => Self::Limit,
            Some(
                "工具权限已撤销"
                | "工具授权已撤销"
                | "当前范围的 tool 权限已撤销"
                | "当前身份没有 tool 权限，不能批准工具"
                | "当前配置或授权已关闭 tool，工具请求已拒绝"
                | "当前配置或授权已关闭 tool，无法批准工具"
                | "本轮不允许工具操作"
                | "CLI 权限已撤销"
                | "当前服务或授权不允许 CLI"
                | "本轮 CLI 仅可查询"
                | "后台写入权限已撤销",
            ) => Self::ToolAccess,
            Some(
                "ACP 仍有工具未结束"
                | "ACP 工具状态未知"
                | "ACP 程序更改了已审批的参数"
                | "OpenCode 更改了正在运行的工具"
                | "Codex 工具身份改变"
                | "Codex 工具状态未知"
                | "Codex 尚有未结束的工具或输出"
                | "工具调用未结束"
                | "工具调用结束事件与起始事件不一致",
            ) => Self::ToolOutcome,
            Some("工具未成功，未创建草稿") => Self::ToolDraft,
            Some("Agent 响应超时") => Self::Timeout,
            Some("Codex 已中止本轮" | "ACP 程序已中止") => Self::Stopped,
            Some(
                "已拒绝写入"
                | "已拒绝工具，未采纳本轮建议"
                | "已拒绝 Codex 工具，未采纳本轮建议"
                | "已拒绝 ACP 工具，未采纳本轮建议",
            ) => Self::Denied,
            Some(
                "Codex 请求失败，请先在原程序核对登录、模型和连接"
                | "ACP 请求失败，请检查模型、登录和连接",
            ) => Self::Connection,
            _ => Self::Unknown,
        }
    }

    pub(in crate::desk) fn check_connection(self) -> bool {
        matches!(
            self,
            Self::Missing
                | Self::Launch
                | Self::UnsafeInstall
                | Self::ProviderUnknown
                | Self::Authentication
                | Self::Service
                | Self::Model
                | Self::Session
                | Self::ServiceChanged
                | Self::Start
                | Self::ProgramExit
                | Self::InputClosed
                | Self::Incomplete
                | Self::Protocol
                | Self::Timeout
                | Self::Connection
                | Self::Unknown
        )
    }

    pub(in crate::desk) fn hint(self) -> &'static str {
        match self {
            Self::Missing => "找不到所选程序。请检查安装位置，或在连接设置中换用其他程序。",
            Self::Launch => "无法启动所选程序。请检查可执行文件和启动配置。",
            Self::UnsafeInstall => "程序路径或权限未通过检查。请核对安装位置和目录权限。",
            Self::Isolation => "无法启动隔离环境。请检查 bubblewrap 是否已安装并可运行。",
            Self::Reported => "提问可能已发出，工作台未自动重发。",
            Self::Project => "请先检查项目文件和程序记录，已执行的命令不会自动回滚。",
            Self::ProviderUnknown => "程序未说明失败原因。请查看 Agent 或模型服务的请求日志。",
            Self::Authentication => "身份验证失败。请检查程序登录或服务凭据。",
            Self::RateLimit => "请求过于频繁。请先核对本轮记录，稍后再试。",
            Self::Quota => "已达到额度或预算上限。请检查账户用量。",
            Self::ContextWindow => "超出模型上下文长度。请精简材料或新建对话。",
            Self::Service => "模型服务暂时不可用。请稍后再试或切换服务。",
            Self::Refusal => "程序拒绝继续本轮。请调整提问。",
            Self::Model => "所选模型不可用或未获确认。请检查模型名称和服务。",
            Self::Session => "程序无法打开原会话。请核对配置或新建对话。",
            Self::SessionExpired => {
                "上次连接已结束。请在程序菜单中关闭“保留本次对话”，需要时再开启。"
            }
            Self::Timeout => "等待程序响应超时。请检查连接。",
            Self::Stopped => "程序已中止本轮。请检查本轮记录。",
            Self::InterruptConfirmed => "程序已确认停止。已执行的操作不会自动撤回。",
            Self::InterruptUnconfirmed => {
                "未收到停止确认。请检查程序是否仍在运行，核对已执行的操作。"
            }
            Self::WriteUnconfirmed => "未收到工作区写入回执。请先核对实际改动，勿重复执行。",
            Self::HistoryUnconfirmed => {
                "连接已中断，重连后仍无法确认完整回复。请核对原会话，提问未重发。"
            }
            Self::Denied => "已拒绝工具操作。请核对此前的执行记录。",
            Self::ServiceChanged => "程序、模型或服务配置已变化。请在连接设置中重新选择。",
            Self::WorkspaceChanged => "工作区已变化。请刷新并核对本轮操作。",
            Self::AccessChanged => "本机权限已变化，本轮已停止。请核对已发内容和工具记录。",
            Self::Unapproved => "程序报告未经审批的工具已执行成功。请立即核对权限和实际变更。",
            Self::ToolAccess => "本轮不允许这项工具操作。请核对授权和执行记录。",
            Self::ToolOutcome => "工具或输出未通过核验。请核对执行记录，勿重复操作。",
            Self::ToolDraft => "工具未全部成功，未创建草稿。请核对执行记录。",
            Self::ProgramExit => "程序异常退出，回复已丢弃。请检查程序运行记录。",
            Self::InputClosed => "程序提前关闭了输入。请核对程序记录，提问可能只发出了一部分。",
            Self::Incomplete => "未收到完整答复。请核对程序记录和已收到的内容。",
            Self::Protocol => "无法核验程序返回的内容。请检查程序版本和输出格式。",
            Self::Limit => "回复或通信量超出上限。请先核对已有内容。",
            Self::Start => "Codex 未确认本轮开始。请检查原程序的配置和会话记录。",
            Self::Connection => "程序报告请求失败。请检查登录、模型和连接。",
            Self::Unknown => "提问可能已发出，工作台未自动重发。请检查程序与模型连接。",
        }
    }
}

// A match on prompt text alone is unsafe. Record a prospective position
// before dispatch. Never search for one after a history reload or pruning.
pub(in crate::desk) struct PlainQuestion {
    at: DraftContext,
    chat: Id,
    before: usize,
}

impl PlainQuestion {
    pub(super) fn capture(
        desk: &Desk,
        input: &ComposerInput,
        materials: bool,
    ) -> Option<Box<Self>> {
        if materials
            || input.shares_focus()
            || desk.agent_project().is_some()
            || desk.drafting()
            || desk.confirm
            || desk.agent_name() == "local"
        {
            return None;
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        if let ComposerInput::Question { skills, .. } = input
            && !skills.is_empty()
        {
            return None;
        }
        Some(Box::new(Self {
            at: DraftContext::new(desk),
            chat: desk.conversation_id(),
            // The visible feed also includes transient events such as changing
            // the Agent. Only the saved conversation receives the answer.
            before: desk
                .conversations()
                .into_iter()
                .find(|entry| entry.id == desk.conversation_id())?
                .count,
        }))
    }

    pub(in crate::desk) fn matches(&self, desk: &Desk, prompt: &str) -> bool {
        self.chat == desk.conversation_id()
            && desk.conversation_warning().is_none()
            && self.at == DraftContext::new(desk)
            && desk.interrupted_prompt() == Some(prompt)
            && matching_tail(&desk.messages, self.before, prompt, desk.agent_name())
    }
}

pub(in crate::desk) const STREAM_INTERRUPTED: &str = "本轮未完成 · 请先核对工具和共享计划。";

fn matching_tail(messages: &[Message], before: usize, prompt: &str, agent: &str) -> bool {
    // The client retains the last 100 messages. A new pair can displace one
    // or two old messages. Still require the exact sender and saved question.
    let before = match before {
        0..=98 => before,
        99 | 100 => 98,
        _ => return false,
    };
    let Some([question, reply]) = messages.get(before..) else {
        return false;
    };
    question.user
        && question.text == prompt
        && question.actor.is_none()
        && question.plan.is_none()
        && question.tools.is_empty()
        && !reply.user
        && reply.actor.as_deref() == Some(agent)
        && reply.text == STREAM_INTERRUPTED
        && reply.plan.is_none()
        && reply.tools.is_empty()
}

#[cfg(test)]
mod interrupted_turn {
    use super::*;
    #[test]
    fn inline_requires_the_exact_appended_pair_and_no_tool_or_partial_reply() {
        let mut log = vec![
            Message {
                user: true,
                actor: None,
                text: "/ask 重复".to_owned(),
                model: None,
                plan: None,
                tools: vec![],
            },
            Message {
                user: false,
                actor: Some("program".into()),
                text: STREAM_INTERRUPTED.to_owned(),
                model: None,
                plan: None,
                tools: vec![],
            },
        ];
        let matches = |log: &[Message], before| matching_tail(log, before, "/ask 重复", "program");
        assert!(matches(&log, 0));
        assert!(!matching_tail(&log, 0, "/ask 重复", "another"));
        let full = log.iter().cloned().cycle().take(100).collect::<Vec<_>>();
        assert!(matches(&full, 98));
        assert!(matches(&full, 99));
        assert!(matches(&full, 100));
        assert!(!matches(&full, 97));
        assert!(!matches(&full, 101));
        assert!(!matches(&log, 100));
        assert!(!matches(&log, 2));
        log.extend_from_within(..);
        assert!(!matches(&log, 0));
        assert!(matches(&log, 2));
        log[3].text.push_str("\n部分回复");
        assert!(!matches(&log, 2));
        log[3].text = STREAM_INTERRUPTED.into();
        log[3].plan = Some(Id::new_v4());
        assert!(!matches(&log, 2));
        log[3].plan = None;
        log[3].tools.push(mcbtodo_client::desk::Tool {
            id: "1".into(),
            name: "可能已写".into(),
            status: "unknown".into(),
            detail: String::new(),
        });
        assert!(!matches(&log, 2));
    }

    #[test]
    fn an_expired_text_session_only_asks_to_reset_the_toggle() {
        let reason = Interruption::native("session_expired");
        assert!(reason.hint().contains("保留本次对话"));
        assert!(!reason.check_connection());
    }

    #[test]
    fn missing_write_receipt_is_not_a_connection_problem() {
        let reason = Interruption::native("write_unconfirmed");
        assert_eq!(reason, Interruption::WriteUnconfirmed);
        assert!(!reason.check_connection());
    }

    #[test]
    fn adapter_errors_distinguish_protocol_and_side_effects() {
        use Interruption::*;
        for (literal, expected, connection) in [
            ("Agent 异常退出，已丢弃回复", ProgramExit, true),
            ("Codex 没有启动本轮", Start, true),
            ("此服务已移除或地址已变化，请重新选择", ServiceChanged, true),
            ("Agent 输入已关闭", InputClosed, true),
            ("ACP 程序未完整结束本轮，没有生成草稿", Incomplete, true),
            ("Codex 最终回复与流式输出不一致", Protocol, true),
            ("回复超过 64 KiB", Limit, false),
            ("已拒绝 ACP 工具，未采纳本轮建议", Denied, false),
            ("当前范围的 tool 权限已撤销", ToolAccess, false),
            ("工作区已变化，请重新核对", WorkspaceChanged, false),
            ("工具未成功，未创建草稿", ToolDraft, false),
            (
                "ACP 程序未经逐次审批即报告工具成功，请检查权限配置",
                Unapproved,
                false,
            ),
            ("Codex 尚有未结束的工具或输出", ToolOutcome, false),
        ] {
            let reason = Interruption::classify(&anyhow::Error::msg(literal), false);
            assert_eq!(reason, expected);
            assert_eq!(reason.check_connection(), connection);
        }
        let ensure_error = (|| -> anyhow::Result<()> {
            anyhow::ensure!(false, "Agent 配置已变化，请重新选择");
            Ok(())
        })()
        .unwrap_err();
        assert_eq!(Interruption::classify(&ensure_error, false), ServiceChanged);
        let exit = anyhow::Error::new(mcbtodo_client::desk::AgentProcessExit::Restricted);
        assert_eq!(Interruption::classify(&exit, false), Reported);
    }

    #[test]
    fn dynamic_diagnostics_cannot_impersonate_sdk_literals() {
        for text in ["已拒绝写入", "等待 /private/token 超时，请检查模型服务"] {
            let error = anyhow::Error::msg(text.to_owned());
            assert_eq!(Interruption::classify(&error, false), Interruption::Unknown);
        }
        let error =
            anyhow::Error::msg("secret command".to_owned()).context("无法识别 Agent 返回的数据");
        assert_eq!(
            Interruption::classify(&error, false),
            Interruption::Protocol
        );
    }

    #[test]
    fn sdk_literals_never_pass_through_untrusted_text_or_mask_typed_errors() {
        let literal =
            anyhow::anyhow!("Codex 请求失败，请检查本机服务是否支持 Responses、工具和多条系统消息");
        assert_eq!(
            Interruption::classify(&literal, false),
            Interruption::ProviderUnknown
        );
        assert_eq!(
            Interruption::classify(&literal, true),
            Interruption::Project
        );
        let private = anyhow::anyhow!("{} /private/token http://localhost", literal);
        let fallback = Interruption::classify(&private, false);
        assert_eq!(fallback, Interruption::Unknown);
        assert!(!fallback.hint().contains("token"));
        let auth = anyhow::Error::new(mcbtodo_client::ClientError::PermissionDenied)
            .context("Agent 响应超时");
        assert_eq!(Interruption::classify(&auth, false), Interruption::Reported);
        let denied = anyhow::anyhow!("已拒绝写入");
        assert_eq!(Interruption::classify(&denied, false), Interruption::Denied);
    }
}

#[cfg(test)]
mod preflight_tests {
    use super::*;
    #[test]
    fn recognized_launch_diagnostics_need_a_known_unsent_request() {
        let error = anyhow::Error::new(std::io::Error::other("secret env and path /tmp/secret"))
            .context("找不到 Agent 程序");
        let missing = Interruption::before_send(&error).unwrap();
        assert!(missing.hint().contains("安装") && !missing.hint().contains("secret"));
        assert!(missing.check_connection());
        assert_eq!(Interruption::classify(&error, false), Interruption::Unknown);
        assert_eq!(
            Interruption::before_send(&anyhow::anyhow!("无法启动 Agent")),
            Some(Interruption::Launch)
        );
        assert_eq!(
            Interruption::before_send(&anyhow::anyhow!("请安装 bubblewrap 以启动独立的会话环境")),
            Some(Interruption::Isolation)
        );
        for err in [
            anyhow::anyhow!("找不到 Agent 程序: /secret"),
            anyhow::Error::msg(String::from("无法启动 Agent")),
            anyhow::anyhow!("已拒绝工具，未采纳本轮建议"),
            anyhow::Error::new(mcbtodo_client::ClientError::PermissionDenied)
                .context("找不到 Agent 程序"),
        ] {
            assert!(Interruption::before_send(&err).is_none());
        }
    }
}

#[cfg(test)]
mod native_errors {
    use super::*;
    #[test]
    fn classify_only_protocol_evidence_not_the_raw_provider_error() {
        for (code, tag) in [
            ("unknown", "未说明失败原因"),
            ("auth", "身份"),
            ("quota", "额度"),
            ("rate_limit", "频繁"),
            ("model", "模型"),
            ("context", "上下文"),
            ("service", "服务"),
            ("refusal", "拒绝"),
            ("timeout", "超时"),
            ("cancelled", "中止"),
            ("session", "会话"),
            ("interrupt_confirmed", "已确认停止"),
            ("interrupt_unconfirmed", "未收到停止确认"),
            ("history_unconfirmed", "未重发"),
            ("incomplete", "完整"),
            ("protocol", "格式"),
        ] {
            let why = Interruption::native(code);
            assert!(why.hint().contains(tag), "{code} → {}", why.hint());
            assert!(!why.hint().contains("提问可能已发出"));
        }
        assert_eq!(
            Interruption::native("private_url/unknown"),
            Interruption::Unknown
        );
        for code in ["context", "rate_limit", "refusal", "quota"] {
            assert!(!Interruption::native(code).check_connection());
        }
        assert_ne!(Interruption::native("unknown"), Interruption::Unknown);
        assert!(!Interruption::native("unknown").hint().contains("Responses"));
    }
}
