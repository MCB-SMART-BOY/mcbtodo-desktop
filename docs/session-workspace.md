# 会话工作区

在[日程](gui-daily.md)里选中一项工作，从会话查看这项工作的进度。想先写给自己，在输入框右下选「本机记录」。想让程序帮忙，先选程序与模型，再决定要带哪些材料。即使右栏显示着工作，普通问题也不会自动附上它。

本页对应 **Desktop 0.16.0**，安装包已内置 SDK 0.16.0，工作区仍用 IPC 13。本机记录无需配置 Agent。在 Linux 上连接原生程序前，先[核对模型和权限](agents.md)。仍在用 0.15.0 时，请看[上一版的会话说明](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/v0.15.0/docs/gui-daily.md)。

## 在会话里写 Markdown

按 `Ctrl+L` 聚焦输入框。试试写一段放映笔记。默认按 `Shift+Enter` 换行。

```markdown
**放映复核**
> 先听字幕最后一个音节。
第 `42` 条已提前 **240** 毫秒。
- [x] 保留原片帧率
- [ ] 确认片尾
```

- 实时排版和[手账](markdown-writing.md)共用原生输入框。把光标放到某个格式上便可改标记，移开后看排版。点右侧的文字图标，或按 `Ctrl+E` 查看源码。再按一次返回，选区和撤销历史保持不变。
- 选中文字后按 `Ctrl+B` 加粗、`Ctrl+I` 斜体。格式菜单还能插入代码、围栏、引用、列表及任务清单。列表换行会续写下一项，在空白项再次换行即可退出。输入法组字期间，先选字。
- 编辑标记、发送消息和改动工作是不同的操作。记录中的清单表示当时的文字。要更新真正的工作，请打开工作详情。授权、工具参数、路径和实际命令按原文核对。
- 消息两侧都可排版。选择「原始记录」查看原始命令、引文、双链目标和已有回执。复制整条正文保留原标记，复制选区取得选中的可见文字。手账里的双链按别名显示，提示块保留标题，成对的 `==高亮==` 在会话中以强调显示。消息不会自动打开链接、读取本地附件或下载远程图片。
- 点文档的「询问文档」，核对文稿节选和接收方后再决定是否发出。反过来，选中回复里的文字，用书本按钮写进可编辑的文档，核对后保存。支持的公式、表格、代码和部分 Mermaid、本地数据图表可以就地阅读。复杂格式有原文可查。
- 在收件箱、日程、关系图、计划、任务中心与审阅中，标题只取行内排版，正文可以分段。编辑标题、查看差异或确认操作时保留需要逐字核对的内容。时间、权限、编号和命令不从排版结果推算。

## 切换与找回

| 想做什么 | 操作 |
| --- | --- |
| 找范围内的会话 | `Ctrl+F` 查标题和分组，可找已隐藏的标题。`Ctrl+N` 新建。 |
| 找正在读的一句话 | `Ctrl+Shift+F` 逐处查找当前会话可见正文。`Esc` 先关查找。`Ctrl+K` 仍是工作台全局搜索。 |
| 切到另一条讨论 | `Ctrl+Tab`、`Ctrl+Shift+Tab` 前后切换。`Ctrl+Alt+R` 回上次会话，`Ctrl+Alt+W` 关标签。关闭标签仍保留会话和已发出的请求。 |
| 检查工作和材料 | `F4` 开合上下文。在宽窗用图钉固定，正文和输入框为右栏留出位置。窄窗用抽屉。 |
| 等另一个会话 | 在上下文中选「等这一轮」。收到结果后自行核对或摘录。等待本身不授权读取其他工作，也不会代发内容。 |

会话菜单可以置顶、标记待跟进、分组和隐藏。分组只影响显示。运行中、待发和未读的会话需先处理再隐藏。置顶、跟进、分组与隐藏状态保存在本机，按工作库、世代、用户和范围区分。

### 暂时离开与重启

切标签时分别保存各自的编辑器、材料、待发和阅读位置。输入框空白时按 `↑` 回看本窗口输入。有文字时在首行连按两次 `↑`。按 `↓` 逐条返回，或点「回到草稿」直接找回原稿和撤销历史。编辑回看的文字会开始改写该条。接收方变化时，重新核对后才可送出。

默认草稿只在当前窗口。需要重启后找回时，在 `F4` 上下文的「本机草稿」选「保留草稿」。每个会话仅保留最多 4,096 个 UTF-8 字节的普通输入。开启后定期保存到本机私有目录，内容未加密。不同登录、范围、工作库或世代的草稿分开。下次打开同一会话点「取回草稿」。命令、工作选择、文件快照、技能、待发和审批不会随文字恢复。点「清除并停用」可停用这项保留。

默认每个会话仅保留最近 100 条消息。进入「往期文字」可选择从现在起保留移出这 100 条的合格正文。`/earlier 音轨` 查找已保留的文字。最多 2,048 条，每条最多 64 KiB，整份编码后最多 4 MiB。识别出的展开材料、工具详情和附件原件不随之保留。可以暂停追加，也可以清除往期文字。最近 100 条、接收程序的记录和已经发出的内容各自独立。

## 下一轮、同一轮与旁问

- **下一轮**　正在回复时，回车换行，`Ctrl+Enter` 把普通问题加入待发。各会话最多 20 条，每条最多 4,096 个 UTF-8 字节。可单独编辑、撤回、手动发送。命令、引用行、工作、技能及材料请单独核对，不放入队列。发出一条待发消息会保留旁边正在编辑的草稿，即使两处文字完全一样。
- **结束后发**　默认手动发送。主动点「结束后发」只为当前一轮之后的第一条生效一次。可改回手动。切换会话或编辑会取消续发，异常、停止、审批或服务变化时先核对状态。不要因为没看见答复就重复提交。
- **补充本轮**　支持交互的前台 Codex 正在工作且允许追加时，可点「补充本轮」。只带普通问题。按补充编号核对程序是否收下。程序追问时按问题逐项作答或跳过，回答追问不会批准工具操作。
- **旁问**　Linux 下 `/btw 这段时间码相差多少？` 另问一次，不带工具、编辑权限和前文，不写进此处的会话记录。仅限已保存、通过检查的 Codex、OpenCode 或 Pi 服务。每个会话同时最多三条。项目模式、待审批、已附材料或工作时不可用。外部程序与服务可能另行保留输入。
- **提醒**　在「活动」打开「会话提醒」，按需选待批准、待回答、已回复、需核对。默认关闭，仅本窗口有效。切到别的应用时系统提醒隐藏会话名和正文。点提醒只尝试回到对应会话，实际显示取决于系统设置。

### 引用、分支与换程序

选中几段回复分别点「引用」。输入框保留每段的出处，可回到原消息。最多标记 16 段。原文撤下、记录变动或内容重复时，先核对原位置，避免删错引文。选中文字再建「引文分支」只把引文放入新草稿。

**从历史中另开讨论。**例如最初四条记录依次是提问、回答、提问、回答。`/fork 3 审片分支` 复制第 3 条提问之前的两条记录，`/fork end` 保留已确认的全文。分支继承本地文字与说话人标注。工具、审批、计划、项目选择、远端会话和历史授权均不继承。新程序不会因此知道旧讨论。

输入 `/compact` 查看可用的普通问答，勾选要交给另一个程序的段落。摘录过长时保留首尾，可以定位全文再核对。展开的材料、工作、命令和未确认的轮次不自动带入。点「加入草稿」，检查接收方、内容和字节数，确认后再发送。原讨论仍在，本地摘录不会重写服务端上下文。

### 图片、文件与审批

在 Linux 上，输入 `@` 或点材料入口选择明确授权的文件。一次最多四份，文本用 UTF-8，合计最多 48 KiB。静态 PNG 每张原图最多 8 MiB、单边 8,192 像素、共 1,200 万像素。重编码后去除原元数据，图片合计最多 5 MiB。图片仅在 Codex 或明确支持图片的 ACP 程序中发送。消息保留附件数量，无法据此重建原件。

先预览这一轮实际会发出的快照。项目内文件按目录逐层核对。回复里提到的文件名不授权程序自动读取。工具审批区按实际交来的参数和补丁展示差异。普通已完成步骤可折叠，写入、失败、未确认与执行中步骤保留单独入口。记录只有摘要时请向来源核对原文。点「仅允许一次」或「拒绝」时会再核查轮次与请求编号。

### 用量与耗时

在回复下可以查看本窗口用量，按会话、模型或日期核对。展开单轮查看程序报告的输入、输出、重试和工具耗时。最近一次用量、上下文长度、账户时段限额分别表示不同的量。缺报不补零，工具可能并行，耗时不能简单相加。不同连接即使显示同一模型名也分开核对。这些数据用于排查运行情况，账单以服务方为准。本窗口最多保留最近 256 轮，关窗清空。

## 从项目交接到下一项工作

例如「核对放映字幕」已提交，仍等负责人复核。「放映前试音」有这项前置。选中工作，在上下文打开「交接」，查看共享成果、待核实的角色说明、项目笔记和后续安排。点交付记录可核对实际轮次，点后续安排可去看工作。收到回答、收到交付与完成工作互相独立。

使用 mcbharness 0.2.0 时，负责人可以在已核对的本地绑定中选择材料。以下环境变量依次指向两个程序、项目目录、工作编号、库目录和归属范围。保留原有身份，在没有成员会话的本地环境中运行。

```bash
"$HARNESS" board --project "$PROJECT" brief "$ITEM" |
  "$DESKTOP" --vault "$VAULT" --scope "$SCOPE" --handoff
```

默认交接单只带工作进度。`--fact` 选笔记，`--profile` 选角色，`--guide` 附角色说明，`--evidence` 附最近一轮可共享结果及复核意见。可在原绑定用 `board check-brief` 重核。Desktop 校验它能看见的工作、范围、修订和轮次，项目笔记与角色说明仍需本人确认。打开预览、切接收方、加入草稿均不会发送或授予权限。拿不准时留在本机记录。

mcbharness 的 `board split` 和 `delegate` 生成建议，正式创建和分派交给负责人。`watch`、`updates --wait 30`、`resume` 分别关注进展、前台等待和重新核对交接。mcbtodo 保管工作、权限、前置、交付及正式回执。只有满足实际条件的工作才可开始。需要重做或确认完成时，回原工作操作。详见 [mcbharness 的协作演练](https://github.com/MCB-SMART-BOY/mcbharness/blob/v0.2.0/docs/coordination.md)。

## 来源与取舍

参考 [gloridifice/e-agent 固定提交 b5b6c93f9e875ae1fcac82ddbde653b226368c60](https://github.com/gloridifice/e-agent/tree/b5b6c93f9e875ae1fcac82ddbde653b226368c60)。下表列出按 MIT 条款改写的 Rust 逻辑。版权归 Koiro(gloridifice)，完整许可见[第三方声明](../THIRD-PARTY-NOTICES.md)。上游路径相对 crates，工作台路径相对 src/desk。

| 上游文件及函数或类型 | 工作台对应实现及差异 |
| --- | --- |
| e-desktop/src/layout.rs 的 Layout::open、close 和 layout/tree.rs 的 Dock::remove_tab | ui/chat/workspace.rs 的 Tabs 保留唯一标签、相邻选择与最近顺序。新目标经 SDK 核准后才关闭旧标签。 |
| e-runtime/src/session_activity.rs 的 Activity、MAX_ACTORS 及 e-client/src/activity.rs 的 Reading::status | session/activity.rs 和 session/routes.rs 以本机 SDK 轮次及审批记录追踪前后台，不引入服务端订阅。 |
| e-frontend/src/composer.rs 的 HistoryNavigation 和 e-desktop/src/ui/composer.rs 的 InputHistory::step、history_key | ui/chat/composer/history.rs、writing.rs 使用原生输入框的选区与组字状态，仅回看本窗口输入。 |
| e-native-ui/src/content/activity.rs 的 group_len 与 code.rs 的 fences、highlight、hunk_start | ui/chat/transcript 下的 tools.rs、patch.rs 与 src/reading/highlight.rs 处理连续工具步骤、代码着色与差异行号。 |
| e-desktop/src/drafts.rs 的 Store | ui/chat/composer/checkpoint.rs 单独保存获准保留的普通输入，并核对原文件。 |
| e-server/src/history/context.rs 的 Snapshot::prepare、e-runtime/src/reply_citations.rs | ui/chat/recap.rs 和 ui/chat/transcript/citations.rs 按可见消息摘录与定位。 |
| e-server/src/shared_session/actor/tasks/watches.rs | session/routes/watch.rs 只订阅这个窗口中的一次回复结果。 |
| e-desktop/src/notifications.rs、ui/toasts.rs、ui/paging.rs、content/reveal.rs | ui/chat/feedback.rs、motion.rs 与 ui/activity/alerts.rs 合并复制反馈、保留阅读位置并控制系统提醒。 |
| e-desktop/src/ui/images.rs、e-agent 与 e-tui 的 path_completion | ui/materials/files 在本机项目目录内逐项检查文件，图片在原生视图中缩放。 |
| e-native-ui/src/content、e-runtime/src/duration.rs | ui/chat/transcript/figure、ui/chat/composer/dialogue.rs 处理受限的本地图表与时间。 |

交互参考还包括 doco/specs/interaction-and-sessions.md、presentation.md，以及 e-desktop 的 desktop.rs、ui/sidebar.rs、ui/conversation/queue.rs，e-runtime 的 prompt_queue.rs，e-frontend 的 syntax.rs 和 e-client 的 conversation/transcript.rs。本机待发、分支、旁问、查找及授权按 mcbtodo 的身份与持久化边界重新实现。没有接入 e-server、远程账号、上游配置、脚本或品牌资源。
