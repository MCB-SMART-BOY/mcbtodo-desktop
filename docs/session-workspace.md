# 会话工作区

会话功能参考 [gloridifice/e-agent 固定提交 b5b6c93f9e875ae1fcac82ddbde653b226368c60](https://github.com/gloridifice/e-agent/tree/b5b6c93f9e875ae1fcac82ddbde653b226368c60)。上游 Rust 代码按 MIT 条款改写，版权归 Koiro(gloridifice)。完整声明见[第三方许可](../THIRD-PARTY-NOTICES.md)。

## 来源和边界

| 上游路径 | 工作台实现 |
| --- | --- |
| `doco/specs/interaction-and-sessions.md`、`doco/specs/presentation.md`、`crates/e-desktop/src/desktop.rs`、`crates/e-desktop/src/ui/sidebar.rs` | 参考打开、关闭、恢复、待跟进和未读的交互。工作台继续使用本机已授权范围、原生 GPUI 控件与原有审批路径。 |
| `crates/e-desktop/src/layout.rs`、`crates/e-desktop/src/layout/tree.rs` | 将标签查找、移除和相邻选择逻辑改写到 `src/desk/ui/chat/workspace`。关闭最后一项显示会话入口，切换失败保留原标签。 |

工作台沿用 mcbtodo-client 的本机记录与读写权限。无需上游服务器、远程配置、资产、终端或模型连接。
