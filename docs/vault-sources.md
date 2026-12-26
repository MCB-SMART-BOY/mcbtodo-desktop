# Linux 工作台的 Vault 来源与跨库引用

工作台通过同一套 SDK 接口列出资料、读取正文、核对固定版本和请求 Agent 取材。当前工作区沿用已登录的会话。添加其他库时，只需填写显示名称和该库签发的服务票据路径。服务负责维护业务身份、资料及授权。

## 配套构建

Linux 默认启用 SDK 的 `vault-service` 功能。联调本地源码时，先在配套核心检出目录构建 `cargo build --locked -p mcbtodo`，再在 Desktop 检出目录运行以下命令。

```bash
export MCB_RUNTIME_DIR=/path/to/mcbtodo/target/debug
cargo xtask sources /path/to/mcbtodo --test
"$MCB_RUNTIME_DIR/mcbtodo" --build-info
target/sources/debug/mcbtodo-desktop --build-info
```

两端的 `workspace_ipc` 应为 12，`workspace_contract` 应为 `segments-v2.plan-set-v1.vault-v1`。构建工具在临时副本中解析本机 SDK，输出目录依次采用 `MCB_SOURCES_TARGET_DIR`、`CARGO_TARGET_DIR`、`target/sources`。正式构建使用注册表 SDK。联调时请使用独立的 HOME 和工作区，按[核心资料来源指南](https://github.com/MCB-SMART-BOY/mcbtodo/blob/main/docs/vault-sources.md)启动服务并签发测试票据。

## 配置连接

本机直接登录的工作区所有者使用 `~/.config/mcbtodo/sources.toml`。持会话票据或远程登录时，在同一目录下使用 `sources.<root>.<epoch>.<user>.toml`。三段均为**当前工作区**的 UUID，分别表示所属库、代次和登录用户。成员不会继承所有者的来源。不同机器可以使用各自的路径、名称和票据。

```toml
[[source]]
name = "展览来信"
ticket = "/absolute/private/exhibition.ticket"

[[source]]
name = "资料室"
ticket = "/absolute/private/library.ticket"
```

目录权限设为 0700，配置与票据文件设为 0600。使用本账号持有的票据，避免将票据、路径或授权材料写入共享库。配置文件区分本机不同连接，能直接读取这些文件的系统账号仍须受信任。更换设备时从服务取得本人的票据，配置后按 R。

## 工作台操作

| 要做的事 | 操作 |
|---|---|
| 进入资料来源 | F2 打开关系图，再按 4 |
| 切换来源、刷新本机连接 | H / L、R |
| 选择、翻页、打开、返回 | ↑ / ↓、P / N、Enter、Esc |
| 关联当前范围或选中工作 | 阅读时按 S 或 W，再按 Enter 确认 |
| 查看当前范围的跨库引用 | T，选择后按 Enter 核对 |
| 共享引用、停止共享 | 管理者在已关联列表按 G，再按 Enter 确认 |
| 替换引用 | 打开新资料，按 E 选择原引用并确认 |
| 解除引用 | 在已关联列表按 X，再按 Enter 确认 |
| 针对已选正文提问 | Q，输入后按 Ctrl+Enter 预览，按 F10 确认发送 |

### 引用归谁管理

跨库关联在当前工作区创建一条 `Cites` 关系。关系记住目标库、代次、类型、对象和版本指纹。原文与标题留在来源服务。工作台按目标库身份查找连接，先核对服务返回的身份和代次，再解引用。遇到同一库的多张票据，先在资料页选择所需账号。授权失败不会改用其他账号重试。

新增关系默认仅管理者可见。共享引用会把关系收进它所属的 Scope。该范围中拥有 `read` 和 `citations` 权限的成员可见引用标识和指纹。需要另行取得来源授权才能读取内容。可以在工作台授权设置中勾选「查看范围共享的跨库引用」。管理者先停止共享，再替换或解除关系。解除关系不依赖来源在线，也不会删除来源中的资料。

服务离线、撤权、对象变更或库重建时保留原关系。版本指纹只用于核对，无法恢复已消失的内容。工作台可从来源目录选取 Resource。对于 SDK 创建的跨库 WorkItem 和 Scope 引用，工作台可以核对其状态。

### 向 Agent 提问

先在会话里选择本机已配置的 Agent。工作台根据服务授权开放正文、关联及提问。确认前请核对模型、接收端、问题与正文。发送时 SDK 再次检查正文和授权，单次问答禁用工具和工作修改。回复只在当前资料页显示，接收端可能保留输入。已发出的内容无法撤回。

切换范围、用户、工作区或离开资料页时，工作台丢弃当前阅读和问答状态。页面保持打开期间约每 10 秒重新检查来源与授权，读取、确认关联及发送时还会重新检查。此机制有轮询和网络延迟。连接失败时可重新加载，发送结果不明时请先核对，避免重复发送。

## 真实窗口验收

`--test` 运行配套测试。设置 `MCB_RUNTIME_DIR` 后还会启动独立 Xvfb、工作区和本地测试 Agent，验证本库阅读及问答。测试环境需要 Xvfb、xdotool、xclip、xkbcomp、xrandr、可用的图形驱动、Rust 编译器和支持用户命名空间的 bubblewrap。

跨服务测试仅使用临时的合成资料。以下变量填写已启动的测试服务所签发的票据绝对路径。

| 变量 | 服务条件 |
|---|---|
| `MCB_VAULT_TICKET` | 启用跨库用例，目录前两份资料应为不同的短文本，允许读取、引用与提问 |
| `MCB_MEMBER_TICKET` | 可选，同库另一成员的票据，允许正文，禁用提问和引用 |
| `MCB_CATALOG_TICKET` | 可选，同库仅可查看目录的票据 |
| `MCB_NATIVE_TICKET` | 可选，第二个独立库，首份文本可读且可引用 |

验收通过键盘操作真实 GPUI 窗口，使用 CLI 在确认前后核对关系、成员和资源清单。测试 Agent 仅在隔离进程中处理合成输入，通过本机回环地址向测试程序报告收到的请求。测试不会向外部模型发送资料。
