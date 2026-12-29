//! Window-only measurements. Retain no prompts, output, filenames, tool
//! arguments, account quotas or provider thread handles. The scope and the
//! active project must both match, even after a parked tab settles.
use super::*;
use mcbtodo_client::desk::{AgentTurnInfo, TokenUsage, TurnMetrics};
use std::{collections::VecDeque, path::PathBuf};

pub(in crate::desk) const LIMIT: usize = 256;
#[derive(Default)]
pub(in crate::desk) struct Ledger(VecDeque<Sample>);

pub(in crate::desk) struct Sample {
    seen: Observation,
    project: Option<PathBuf>,
    pub chat: Id,
    pub id: Id,
    pub turn: u64,
    pub model: String,
    pub at: chrono::DateTime<chrono::Utc>,
    pub delivered: bool,
    pub metrics: TurnMetrics,
    pub tokens: Option<TokenUsage>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(in crate::desk) enum Group {
    #[default]
    Thread,
    Model,
    Day,
}

#[derive(Default)]
pub(in crate::desk) struct Summary {
    pub label: String,
    pub turns: usize,
    pub confirmed: usize,
    pub reported: usize,
    pub tokens: u128,
    pub durations: usize,
    pub duration_ms: u64,
    pub retries: u64,
}

impl Ledger {
    pub(super) fn settle(&mut self, desk: &Desk, receipt: &TurnReceipt) {
        if receipt.state.progress != QuestionProgress::NotSent
            && let Some(info) = desk.agent_turn_info()
            && info.id != 0
        {
            self.add(desk, receipt.id, info, receipt.delivered);
        }
    }

    fn add(&mut self, desk: &Desk, id: Id, info: AgentTurnInfo, delivered: bool) {
        if self.0.iter().any(|e| e.id == id) {
            return;
        }
        let label = desk.active_model().map_or("程序默认", |(name, _)| name);
        let model = if info.metrics.rerouted {
            "程序已改用其他模型".to_owned()
        } else {
            format!("{} · {label}", desk.agent_name())
        };
        if self.0.len() >= LIMIT {
            self.0.pop_back();
        }
        self.0.push_front(Sample {
            seen: Observation::capture(desk),
            project: desk.agent_project().map(|p| p.path().to_owned()),
            chat: desk.conversation_id(),
            id,
            turn: info.id,
            model,
            at: chrono::Utc::now(),
            delivered,
            metrics: info.metrics,
            tokens: info.tokens,
        });
    }
    pub(in crate::desk) fn recent<'a>(
        &'a self,
        desk: &'a Desk,
    ) -> impl Iterator<Item = &'a Sample> {
        self.0.iter().filter(move |e| e.visible(desk))
    }
    pub(in crate::desk) fn clear(&mut self, desk: &Desk) {
        self.0.retain(|e| !e.visible(desk))
    }
    pub(in crate::desk) fn summary(&self, desk: &Desk, group: Group) -> Vec<Summary> {
        let mut result = Vec::<Summary>::new();
        let mut positions = std::collections::BTreeMap::<String, usize>::new();
        for e in self.recent(desk) {
            let label = match group {
                Group::Thread if e.chat != desk.conversation_id() => continue,
                Group::Thread => "当前会话".to_owned(),
                Group::Day => {
                    e.at.with_timezone(&desk.zone)
                        .format("%Y-%m-%d")
                        .to_string()
                }
                Group::Model => e.model.clone(),
            };
            let index = *positions.entry(label.clone()).or_insert_with(|| {
                let n = result.len();
                result.push(Summary {
                    label,
                    ..Default::default()
                });
                n
            });
            let s = &mut result[index];
            s.turns += 1;
            s.confirmed += usize::from(e.delivered);
            s.retries += u64::from(e.metrics.retries);
            if let Some(ms) = e.metrics.duration_ms {
                s.durations += 1;
                s.duration_ms = s.duration_ms.saturating_add(ms);
            }
            if let Some(t) = e.tokens {
                // The thread total is cumulative and is never additive.
                s.reported += 1;
                s.tokens += u128::from(t.last_total);
            }
        }
        result
    }
}

impl Sample {
    fn visible(&self, desk: &Desk) -> bool {
        self.seen.same_scope(desk)
            && self.project.as_deref() == desk.agent_project().map(|p| p.path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::desk::TokenUsage;

    fn info(i: u64) -> AgentTurnInfo {
        AgentTurnInfo {
            id: i,
            tokens: Some(TokenUsage {
                last_input: 70,
                last_cached: 20,
                last_output: 30,
                last_total: 100,
                total: 100 * i,
                window: Some(4096),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn summaries_never_sum_thread_totals_or_implicitly_cross_a_scope() {
        let mut ledger = Ledger::default();
        let mut d = crate::desk::tests::desk();
        let key = Id::new_v4();
        ledger.add(&d, key, info(1), true);
        ledger.add(&d, key, info(1), true);
        ledger.add(&d, Id::new_v4(), info(2), false);
        let total = ledger.summary(&d, Group::Thread).remove(0);
        assert_eq!(
            (total.turns, total.reported, total.tokens, total.confirmed),
            (2, 2, 200, 1)
        );
        assert_eq!(total.durations, 0);
        let original = d.scope;
        d.scope = Id::new_v4();
        assert!(ledger.recent(&d).next().is_none());
        assert!(ledger.summary(&d, Group::Model).is_empty());
        ledger.clear(&d);
        d.scope = original;
        assert!(ledger.recent(&d).next().is_some());
        ledger.clear(&d);
        assert!(ledger.recent(&d).next().is_none());
    }

    #[test]
    fn the_ledger_is_bounded_and_missing_reporting_does_not_count_as_free() {
        let mut ledger = Ledger::default();
        let d = crate::desk::tests::desk();
        for n in 1..=LIMIT + 2 {
            let mut t = info(n as u64);
            if n == LIMIT {
                t.tokens = None;
                t.metrics.duration_ms = Some(0);
            }
            ledger.add(&d, Id::new_v4(), t, true);
        }
        let total = ledger.summary(&d, Group::Day).remove(0);
        assert_eq!(total.turns, LIMIT);
        assert_eq!(total.durations, 1);
        assert_eq!(total.reported, LIMIT - 1);
        assert_eq!(total.tokens, 100 * (LIMIT - 1) as u128);
        assert_eq!(ledger.recent(&d).count(), LIMIT);
    }
}
