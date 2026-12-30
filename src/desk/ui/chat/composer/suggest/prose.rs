//! Local writing help. Match a short, complete verb phrase, never inspect a
//! file or contact a model to guess what the user intends to share.
use super::Item;

pub(super) const PHRASE_LIMIT: usize = 96;

#[derive(Default)]
pub(super) struct Context {
    pub local: bool,
    pub materials: bool,
    pub work: bool,
    pub reply: bool,
}

impl Context {
    pub fn continue_phrase(&self, text: &str) -> Option<&'static str> {
        if self.local || text.len() > PHRASE_LIMIT || text.contains(['\n', '\r']) {
            return None;
        }
        let text = text.trim_start();
        let verb = ["请帮我", "帮我", "请你", "请"]
            .into_iter()
            .find_map(|intro| text.strip_prefix(intro))
            .unwrap_or(text);
        Some(match verb {
            "检查" | "核对" | "对照" if self.materials => {
                "所附材料，逐条列出差异、依据和待确认项。"
            }
            "检查" | "核对" if self.work => "所附工作的前置条件，列出还缺的步骤。",
            "检查" | "核对" => "以下内容，标出问题并说明修改理由。",
            "总结" | "整理" | "梳理" if self.materials => {
                "所附材料，分成结论、依据和下一步。"
            }
            "总结" | "整理" | "梳理" if self.work => "所附工作的进展、阻塞和下一步。",
            "总结" | "整理" | "梳理" if self.reply => {
                "上一步的结论，区分已确认和待确认的内容。"
            }
            "总结" | "整理" | "梳理" => "以下内容，列出要点和行动项。",
            "继续" if self.reply => "说明上一步的依据，给出一个可以验证的例子。",
            "分析" if self.materials => "所附材料的共同点、冲突和缺失信息。",
            "分析" if self.work => "所附工作有哪些风险，可以先做哪一步。",
            "分析" => "以下问题，分别给出可能的原因和验证方法。",
            "拆解" | "分解" if self.work => "所附工作，按依赖顺序列出每一步和验收条件。",
            "比较" | "对比" if self.materials => "所附材料中的方案，说明适用场景、代价和风险。",
            "比较" | "对比" => "以下方案的代价和风险，并说明选择依据。",
            "安排" | "规划" if self.work => "所附工作，结合已有排期给出可行的时间段。",
            "解释" if self.reply => "上一步中最关键的假设，并举一个反例。",
            _ => return None,
        })
    }

    pub fn choices(&self, caret: usize) -> Vec<Item> {
        let mut choices = Vec::new();
        let mut add = |name: &str, value: &str| {
            let preview = value.trim_end().replace('\n', "  ");
            choices.push(Item::edit(name, preview, caret..caret, value, value.len()));
        };
        if self.local {
            add("列清单", "- [ ] ");
            add("记录要点", "## 要点\n\n- ");
            add("会议纪要", "## 结论\n\n## 待办\n\n- [ ] ");
        } else {
            if self.work {
                add("当前工作", "请检查所附工作的前置条件，列出可以先做的一步。");
            }
            if self.materials {
                add("核对材料", "请对照所附材料列出差异，标明依据和未确认项。");
            }
            if self.reply {
                add("继续追问", "请解释上一步的依据，并指出仍须确认的地方。");
            }
            add(
                "拆解任务",
                "请按先后顺序列出可执行的步骤，说明每一步如何验收。",
            );
            add("比较方案", "请比较可行方案的代价与风险，再给出你的建议。");
        }
        choices
    }
}
