# 会话工作区

沿用 Desktop 0.15 的工作台、原生 GPUI 编辑器、主题和用户首选项。会话仍由 mcbtodo-client 0.15.0 读写，沿用配对核心 0.12.2 的工作区协议和权限。以下操作不会替用户授权新的工作、项目或文件。

## 切换与找回

- 通过左侧列表、标签或 Ctrl+F 查找并打开当前工作范围的会话。查找也包括已隐藏标题和分组。Ctrl+Shift+F 在当前会话查找正文，Ctrl+K 仍是全局搜索。Ctrl+L 聚焦会话输入，Ctrl+N 新建。
- 桌面用 Ctrl+Tab 或 Ctrl+Shift+Tab 切换已打开的标签，Ctrl+Alt+R 返回上次会话，Ctrl+Alt+W 关闭标签。关闭标签保留会话和仍在运行的请求。停止回复要单独操作，收到结束结果前仍显示正在停止。
- 在会话操作菜单或列表右键菜单中置顶、标记待跟进、分组或隐藏。分组使用本人可见的范围名称，重名时显示路径。列表分组只影响显示，发送仍采用原来的用户、范围、接收方和授权。运行中、待发和未读的会话需先处理再隐藏。
- F4 临时查看上下文。宽窗可用图钉固定，与正文并列查看当前范围、工作、材料和已披露的工具详情。窄窗使用单层抽屉。这里只提供一个正文区，未引入无限分屏或终端面板。

## 草稿、待发和关闭

- 每个窗口按工作库、库世代、用户、登录会话、范围及会话 ID 隔离编辑器。切换时保留草稿、编辑状态、材料、待发和阅读位置。打开标签、阅读位置、草稿、待发、输入历史和临时旁问随窗口结束而释放。退出时核对未保存输入、后台回复或未确定的结果。停止已发请求不能撤销已发生的操作。
- 本机记录沿用 SDK 归档，每个会话最多保留最近 100 条消息。上下文固定状态沿用会话首选项。仅置顶、跟进、分组和隐藏另外保存到本机状态目录的 chat-shelf 文件，按库、世代、用户和范围隔离。文件上限 4 KiB，遇到新版本、冲突或写入失败会提示本窗口限制，保留原文件。
- 正在回复时可把普通文字加入待发，每个会话最多 20 条，每条最多 4096 个 UTF-8 字节。每条均需手动发送。切换、回到前台、批准和回复完成都不会自动发下一条。发送前可以修改、撤回，发送后仅可停止。出现异常时按原轮次核对，避免重复提交。命令、附件、工作和技能不排队。程序、服务、模型、连接、上下文或权限变化均须重新核对，最终仍通过 SDK 的正常检查。
- 引用会把所选文字放进输入框。没有选区时取该条消息的完整正文，Markdown 标记随正文保留。分支会新建本机会话，核对新 ID 和来源身份后把引用放入新草稿。原会话的消息历史、项目通道、工具结果、审批、材料和待发不会复制。需自行选择接收方并发送。
- Linux 下的 /btw 加普通问题会显式发起一次独立旁问。仅支持已保存、通过权限核查的 Codex、OpenCode 或 Pi 模型服务，每个会话同时最多三条。项目模式、待审批、附工作或材料等情况不可用。仅把问题交给 SDK 的临时文字资源接口，禁用工具、编辑和对话续接。旁问不写入会话归档，外部服务的数据留存规则仍然适用。

## 工具与审批

常规且已完成的相邻步骤可折叠。写入、失败、不确定和正在进行的请求保留单独入口。文件差异只解析程序实际提交的参数或已返回的补丁，界面不会根据路径读取磁盘。未知字段、格式不完整或超过展示上限时保留参数供核对。若归档中只有摘要，就无法据此还原完整文件。允许一次和拒绝会再次比对当前轮次与请求，并交给原 SDK 审批流程。切换到其他会话不会批准原请求。

## 来源与取舍

参考 [gloridifice/e-agent 固定提交 b5b6c93f9e875ae1fcac82ddbde653b226368c60](https://github.com/gloridifice/e-agent/tree/b5b6c93f9e875ae1fcac82ddbde653b226368c60)。下表列出按 MIT 条款改写的 Rust 逻辑。版权归 Koiro(gloridifice)，完整许可见[第三方声明](../THIRD-PARTY-NOTICES.md)。上游路径相对 crates，工作台路径相对 src/desk。

| 上游文件及函数或类型 | 工作台对应实现及差异 |
| --- | --- |
| e-desktop/src/layout.rs 的 Layout::open、close 和 layout/tree.rs 的 Dock::remove_tab | ui/chat/workspace.rs 的 Tabs 保留唯一标签、相邻选择与最近顺序。新目标经 SDK 核准后才关闭旧标签。 |
| e-runtime/src/session_activity.rs 的 Activity、MAX_ACTORS 及 e-client/src/activity.rs 的 Reading::status | session/activity.rs 和 session/routes.rs 以本机 SDK 轮次及审批记录追踪前后台，不引入服务端订阅。 |
| e-frontend/src/composer.rs 的 HistoryNavigation 和 e-desktop/src/ui/composer.rs 的 InputHistory::step、history_key | ui/chat/composer/history.rs、writing.rs 使用原生输入框的选区与组字状态，仅回看本窗口输入。 |
| e-native-ui/src/content/activity.rs 的 group_len 与 code.rs 的 fences、highlight、hunk_start | ui/chat/transcript 下的 tools.rs、highlight.rs、patch.rs 处理连续工具步骤、代码着色与差异行号。 |

交互参考还包括 doco/specs/interaction-and-sessions.md、presentation.md，以及 e-desktop 的 desktop.rs、ui/sidebar.rs、ui/conversation/queue.rs，e-runtime 的 prompt_queue.rs，e-frontend 的 syntax.rs 和 e-client 的 conversation/transcript.rs。本机待发、分支、旁问、查找及授权按 mcbtodo 的身份与持久化边界重新实现。没有接入 e-server、远程账号、上游配置、脚本或品牌资源。
