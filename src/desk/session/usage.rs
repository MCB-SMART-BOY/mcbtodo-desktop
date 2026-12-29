//! Window-only measurements. Retain no prompts, output, filenames, tool
//! arguments, account quotas or provider thread handles. The scope and the
//! active project must both match, even after a parked tab settles.
use super::*;
use mcbtodo_client::desk::{AgentTurnInfo, TokenUsage, TurnMetrics};
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
};

pub(in crate::desk) const LIMIT: usize = 256;
#[derive(Default)]
pub(in crate::desk) struct Ledger(VecDeque<Sample>);

// Exact, window-local selection, never serialized or included in Debug.
// Existing model labels can include an address. A one-off local service can
// have no ID at all. Neither address belongs in the human-readable caption.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Selection {
    program: String,
    model: Option<(String, bool)>,
    service: Option<Id>,
    endpoint: Option<String>,
}

impl Selection {
    fn capture(desk: &Desk) -> Self {
        Self {
            program: desk.agent_name().into(),
            model: desk
                .active_model()
                .map(|(label, personal)| (label.into(), personal)),
            service: desk.active_service_id(),
            endpoint: desk.active_endpoint().map(str::to_owned),
        }
    }

    fn title(&self) -> (&str, &str) {
        let name = self.model.as_ref().map_or("程序默认", |(label, _)| {
            label
                .split_once(" · http")
                .map_or(label.as_str(), |(name, _)| name)
        });
        (&self.program, name)
    }
}

pub(in crate::desk) struct Sample {
    seen: Observation,
    project: Option<PathBuf>,
    pub chat: Id,
    pub id: Id,
    pub turn: u64,
    selection: Selection,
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
        if self.0.len() >= LIMIT {
            self.0.pop_back();
        }
        self.0.push_front(Sample {
            seen: Observation::capture(desk),
            project: desk.agent_project().map(|p| p.path().to_owned()),
            chat: desk.conversation_id(),
            id,
            turn: info.id,
            selection: Selection::capture(desk),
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

    // Assign numbers in first-seen order within the visible history. Hidden
    // scopes cannot cause gaps or reveal that another connection exists.
    pub(in crate::desk) fn model_labels<'a>(
        &'a self,
        desk: &Desk,
    ) -> impl Fn(&Sample) -> String + 'a {
        let mut connections = BTreeMap::<_, BTreeMap<&Selection, usize>>::new();
        for e in self.0.iter().rev().filter(|e| e.visible(desk)) {
            let sources = connections.entry(e.selection.title()).or_default();
            let next = sources.len() + 1;
            sources.entry(&e.selection).or_insert(next);
        }
        move |e| {
            let (program, name) = e.selection.title();
            let mut label = if e.metrics.rerouted {
                format!("{program} · 原选 {name}")
            } else {
                format!("{program} · {name}")
            };
            if let Some(sources) = connections.get(&(program, name))
                && sources.len() > 1
                && let Some(number) = sources.get(&e.selection)
            {
                label.push_str(&format!(" · 连接 {number}"));
            }
            if e.metrics.rerouted {
                label.push_str(" · 已改道");
            }
            label
        }
    }

    pub(in crate::desk) fn summary(&self, desk: &Desk, group: Group) -> Vec<Summary> {
        #[derive(PartialEq, Eq, PartialOrd, Ord)]
        enum Key<'a> {
            Thread,
            Day(chrono::NaiveDate),
            Model(&'a Selection, bool),
        }
        let mut result = Vec::<Summary>::new();
        let mut positions = BTreeMap::new();
        let labels = std::cell::LazyCell::new(|| self.model_labels(desk));
        for e in self.recent(desk) {
            let key = match group {
                Group::Thread if e.chat != desk.conversation_id() => continue,
                Group::Thread => Key::Thread,
                Group::Day => Key::Day(e.at.with_timezone(&desk.zone).date_naive()),
                Group::Model => Key::Model(&e.selection, e.metrics.rerouted),
            };
            let index = *positions.entry(key).or_insert_with_key(|key| {
                let n = result.len();
                let label = match key {
                    Key::Thread => "当前会话".into(),
                    Key::Day(day) => day.to_string(),
                    Key::Model(..) => labels(e),
                };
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
    pub(in crate::desk) fn matches_selection(&self, desk: &Desk) -> bool {
        self.selection == Selection::capture(desk)
    }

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
    fn changed_models_do_not_share_a_bucket_with_each_other_or_the_original_choice() {
        let mut ledger = Ledger::default();
        let d = crate::desk::tests::desk();
        ledger.add(&d, Id::new_v4(), info(1), true);
        let mut rerouted = info(2);
        rerouted.metrics.rerouted = true;
        ledger.add(&d, Id::new_v4(), rerouted, true);
        let mut unknown = rerouted;
        unknown.id = 3;
        unknown.tokens = None;
        ledger.add(&d, Id::new_v4(), unknown, true);
        ledger.0[0].selection.model = Some(("other".into(), false));
        let groups = ledger.summary(&d, Group::Model);
        assert_eq!(groups.len(), 3);
        assert!(groups[0].label.contains("原选 other · 已改道"));
        assert_eq!(groups[0].reported, 0);
        assert!(groups[1].label.contains("原选 程序默认 · 已改道"));
        assert_eq!(groups[1].reported, 1);
        assert!(!groups[2].label.contains("已改道"));
        assert!(!ledger.0[0].matches_selection(&d));
        assert!(ledger.0[1].matches_selection(&d));
    }

    #[test]
    fn same_name_connections_are_distinct_and_only_numbered_within_visible_history() {
        let mut ledger = Ledger::default();
        let d = crate::desk::tests::desk();
        let mut outside = d.clone();
        outside.scope = Id::new_v4();
        let saved = Id::new_v4();
        for (n, (desk, port, service)) in [
            (&outside, 9999, None),
            (&d, 1234, None),
            (&d, 1234, None),
            (&d, 2345, None),
            (&d, 2345, Some(saved)),
            (&d, 2345, Some(Id::new_v4())),
        ]
        .into_iter()
        .enumerate()
        {
            ledger.add(desk, Id::new_v4(), info(n as u64 + 1), true);
            let e = &mut ledger.0[0];
            e.selection.model = Some(("same".into(), false));
            e.selection.endpoint = Some(format!("http://127.0.0.1:{port}/v1"));
            e.selection.service = service;
            if n == 2 {
                e.chat = Id::new_v4();
            }
        }
        let groups = ledger.summary(&d, Group::Model);
        assert_eq!(groups.len(), 4);
        for (n, group) in groups.iter().rev().enumerate() {
            assert_eq!(group.label, format!("local · same · 连接 {}", n + 1));
            assert_eq!(group.turns, if n == 0 { 2 } else { 1 });
        }
        assert_eq!(ledger.summary(&d, Group::Thread)[0].turns, 4);
        assert_eq!(
            ledger.summary(&outside, Group::Model)[0].label,
            "local · same"
        );
        ledger.0[0].project = Some("other-project".into());
        assert_eq!(ledger.summary(&d, Group::Model).len(), 3);
    }

    #[test]
    fn personal_provider_labels_keep_the_address_out_of_each_caption() {
        let mut ledger = Ledger::default();
        let d = crate::desk::tests::desk();
        for n in 1..=2 {
            ledger.add(&d, Id::new_v4(), info(n), true);
            ledger.0[0].selection.model =
                Some((format!("provider/m · https://host-{n}.invalid/v1"), true));
        }
        let groups = ledger.summary(&d, Group::Model);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].label, "local · provider/m · 连接 2");
        assert_eq!(groups[1].label, "local · provider/m · 连接 1");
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
