# mcbtodo Desktop 手册

本页对应 Desktop 0.16.0。查看[日程范围](gui-daily.md#筛选日程里的工作范围)、[手账排版](markdown-writing.md)和[共享模型服务](agents.md#让多个程序共用服务)。[0.15.0 的手册](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/v0.15.0/docs/README.md)和[0.14.0 的手册](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/v0.14.0/docs/README.md)仍可查阅。已安装 Desktop 0.13.0 的读者可查看[原界面手册](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/8f22d233dd0d127042ecbb4f9a5f90a5fadcd633/docs/README.md)。第一次用，先[选择安装包](install.md)，再[在空目录排一场试放](first-work.md)。保留原库升级前，先[检查版本、回执和备份](recovery.md)。手机请从 [Android 手册](../android/README.md)开始。

## 按眼前的工作找

[会话书写与接续](session-workspace.md)介绍实时 Markdown、草稿恢复、待发消息及项目交接。按 `F9` 可从当前范围查看[所有子范围的依赖](gui-daily.md#在关系图上对照集合)。

| 需要做什么 | 打开哪一页 |
| --- | --- |
| 给周历腾地方、找到隐藏的窗口 | [三栏底部按钮](gui-daily.md#把空间留给日程) · [系统托盘](gui-daily.md#从系统托盘找回窗口) |
| 只记得一个关键词 | [全局查找](gui-daily.md#查找工作和整理收件) · [选中资料问 AI](gui-daily.md#让-ai-核对选中的资料) |
| 看哪些事情卡住了 | [工作项和关系图](gui-daily.md#在关系图上对照集合) · [解锁和撤销](first-work.md#从等待到解锁) |
| 从笔记或来信开始 | [提取手账中的工作](gui-daily.md#从手账开始) · [整理收件](gui-daily.md#整理收件与回复) · [接入 mcbmail](vault-sources.md) |
| 给一项工作留几段时间 | [多段排期](gui-daily.md#同一工作分几次做) · [周历与月历](gui-daily.md#在周历和月历看某一天) |
| 一起改一周的安排 | [创建共享草稿](gui-daily.md#哪些操作需要确认) · [审阅、提交和撤回](gui-daily.md#一起审阅一份计划) |
| 让 Agent 协助 | [选择项目与批准操作](agents.md) · [带上材料](gui-daily.md#在独立会话里继续工作) · [复核交付](gui-daily.md#查看任务中心与-agent-历史) |
| 与别人共用一个库 | [添加成员和授权](gui-daily.md#团队授权与交接) · [远程连接](gui-daily.md#连接远程工作区) · [核对账号](gui-daily.md#从左栏切换账号) |
| 无法确认保存结果 | [按屏幕提示恢复](recovery.md) · [查活动和原始回执](gui-daily.md#查看活动与核对回执) |

## 快捷键和启动参数

以下是默认的 **SQLite 工作台**。先关闭弹窗、退出文字输入框。在编辑框中，撤销可能只影响正在输入的文字。手账、收件箱等页面有各自的按键。独立的 Linux [Markdown 工作台](markdown.md)使用另一套快捷键。

| 操作 | 入口 |
| --- | --- |
| 周历、月历、工作项、关系图 | F6、F7、F8、F9 |
| 选中工作后安排、完成、撤销最近一次修改 | t、x、Ctrl+Z |
| 收放工作台、当前列表、右侧详情 | Ctrl+Alt+B、Ctrl+Shift+B、F4 |
| 全局查找、打开会话、审阅计划 | Ctrl+K、Ctrl+L、Ctrl+P |
| 切换工作范围、打开设置、查看快捷键、重连 | Ctrl+Shift+S、`Ctrl+,`、F1、F5 |

给 `mcbtodo-desktop` 加启动参数时，先决定要打开哪个库。用 `--choose` 选择目录或恢复备份，用 `--vault 路径` 打开指定的本地工作区，用 `--remote` 选择远程工作区。用 `--week` 看周历，或用 `--review` 看待处理工作。`--date YYYY-MM-DD` 固定观察日，`--timezone Asia/Shanghai` 设定时区。用 `--build-info` 单独检查版本。参数组合见[命令行入口](../src/main.rs)。

[真实窗口示例](gui-daily.md#工作台实拍) · [设置](gui-daily.md#打开桌面设置) · [平台条件和下载表](install.md#按平台下载) · [第三方许可](../THIRD-PARTY-NOTICES.md)

## 理解行为或参与维护

- [时间、依赖和交付如何影响结果](how-it-works.md)解释排期为什么不会解除阻塞、为什么要保留请求编号。
- [从源码构建与反馈](../CONTRIBUTING.md)面向修改代码和报告问题的读者。[工程手册](xtask.md)记录本地 SDK 联调、窗口验收和打包过程。
- [返回项目首页](../README.md)
