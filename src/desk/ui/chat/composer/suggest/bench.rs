//! Offline replay of the text-only portion of Change + one focused paint.
//! No Workbench, window, directory lookup, session or provider is constructed.
use super::*;
use gpui_kit::SharedString;
use std::{hint::black_box, time::Instant};

type History = history::Recall<()>;

fn value(text: &Rope) -> SharedString {
    // gpui-base InputBaseState::value before the fast path.
    SharedString::new(text.to_string())
}

fn prepare(text: &str, caret: usize) -> Option<String> {
    parse(text, caret)
        .filter(|t| t.trigger == Trigger::Mention('@'))
        .map(|t| t.query.to_owned())
}

// Keep only local work. For @/$ stop at the token and replacement range.
fn options(text: &str, caret: usize, history: &History, fast: bool) -> Vec<Item> {
    if let Some(token) = parse(text, caret) {
        black_box((&token.trigger, token.query, &token.range));
        if token.trigger == Trigger::Command {
            return commands(token.query)
                .into_iter()
                .map(|(name, detail)| {
                    let value = if text[token.range.end..].starts_with(char::is_whitespace) {
                        name.trim_end()
                    } else {
                        name
                    };
                    Item::edit(
                        name.trim_end(),
                        detail,
                        token.range.clone(),
                        value,
                        value.len(),
                    )
                })
                .collect();
        }
        return vec![];
    }
    let mut rows = syntax::suggestions(text, caret);
    if rows.is_empty()
        && caret == text.len()
        && (!fast || text.len() < input::HISTORY_LIMIT)
        && !text.trim_start().starts_with(['/', '>'])
    {
        if let Some(entry) = history.continuation(text) {
            let rest = &entry[caret..];
            rows.push(Item::edit(
                entry,
                "本次会话的输入",
                caret..caret,
                rest,
                rest.len(),
            ));
        } else if !fast || text.len() <= prose::PHRASE_LIMIT {
            black_box(prose::Context::default().continue_phrase(text));
        }
    }
    rows
}

#[derive(Clone, Copy, PartialEq)]
enum Path {
    Original,
    Previous,
    Current,
}

fn replay(
    rope: &Rope,
    caret: usize,
    history: &History,
    path: Path,
) -> (Option<usize>, bool, Vec<Item>, bool) {
    if path == Path::Original {
        // No active budget error. The previous caller still evaluated value().
        black_box(value(rope));
        black_box(ScrollHandle::default());
        let query = prepare(&value(rope), caret);
        let empty = value(rope).is_empty();
        let rows = options(&value(rope), caret, history, false);
        let browsing = history.browsing(&value(rope));
        return (query.map(|q| black_box(q).len()), empty, rows, browsing);
    }
    if path == Path::Current {
        let state = State::default();
        let query = if input::may_prepare(rope, caret) {
            match state.material.probe(rope, caret, 1, 1) {
                Probe::Query(q) => Some(q),
                _ => None,
            }
        } else {
            None
        };
        let rows = if input::automatic(rope, caret) {
            if let Some(s) = rope.as_str() {
                options(s, caret, history, true)
            } else {
                match state.material.probe(rope, caret, 1, 1) {
                    Probe::Query(q) => {
                        black_box(q);
                        vec![]
                    }
                    Probe::Suppressed => vec![],
                    Probe::Fallback => options(&draft_text(rope), caret, history, true),
                }
            }
        } else {
            vec![]
        };
        return (
            query.map(|q| black_box(q).len()),
            rope.len() == 0,
            rows,
            history.parked_draft(rope).is_some(),
        );
    }
    // Previous implementation retained the flattened source for comparison.
    let prepared = previous(rope, caret);
    let rows = if let Some((source, query)) = &prepared
        && rope == source
    {
        black_box(query);
        vec![]
    } else if input::automatic(rope, caret) {
        options(&draft_text(rope), caret, history, true)
    } else {
        vec![]
    };
    (
        prepared.map(|(_, q)| black_box(q).len()),
        rope.len() == 0,
        rows,
        history.parked_draft(rope).is_some(),
    )
}

fn previous(rope: &Rope, caret: usize) -> Option<(String, std::rc::Rc<str>)> {
    if !input::may_prepare(rope, caret) {
        return None;
    }
    let text = draft_text(rope);
    let token = parse(&text, caret)?;
    if token.trigger != Trigger::Mention('@') {
        return None;
    }
    let query = std::rc::Rc::from(token.query);
    Some((text.into_owned(), query))
}

const KEYS: usize = 16;
const ROUNDS: usize = 25;

#[test]
#[ignore = "manual offline microbenchmark, use --ignored --nocapture --test-threads=1"]
fn synthetic_composer_latency() {
    let mut history = History::default();
    for i in 0..100 {
        let entry = format!("核对今天的学习计划第{i}项");
        history.record(history::Snapshot::caret(entry.clone(), entry.len()));
    }
    println!(
        "shape,case,chars,bytes,original_p50,previous_p50,current_p50,original_p95,previous_p95,current_p95"
    );
    for n in [128, 4096, 16384, 65536] {
        for (shape, unit) in [
            ("plain", "中文草稿"),
            (
                "paragraph",
                "第一段中文说明，包含标点和多行内容。\n第二行补充说明。\n\n",
            ),
            (
                "markdown",
                "## 标题\n- [ ] **重点** [资料](path) `示例`\n```rs\n@忽略 $x\n```\n> 引用\n\n",
            ),
        ] {
            // Only complete blocks, including at the middle insertion point.
            let size = unit.chars().count();
            let half = unit.repeat(n / 2 / size) + &"文".repeat(n / 2 % size);
            let middle = half.len();
            let body = half.repeat(2);
            for case in ["typing", "motion", "fence"] {
                material_sequence(&body, shape, case, n, &history);
            }
            for (case, at, before, key, continuous) in [
                ("append", body.len(), "", '文', true),
                ("middle", middle, "", '文', true),
                ("material", body.len(), " @资", '料', false),
                ("skill", body.len(), " $pl", 'a', false),
                ("bold", middle, "*", '*', false),
                ("command", 0, "/f", 'o', false),
            ] {
                let mut seed = body.clone();
                if case == "bold" || case == "command" {
                    seed.insert(at, ' ');
                }
                seed.insert_str(at, before);
                let seed = Rope::from(seed.as_str());
                let start = at + before.len();
                let mut times = [vec![], vec![], vec![]];
                for round in 0..ROUNDS + 2 {
                    for step in 0..3 {
                        let index = (round + step) % 3;
                        let path = [Path::Original, Path::Previous, Path::Current][index];
                        let mut rope = seed.clone();
                        let mut caret = start;
                        for _ in 0..KEYS {
                            if !continuous {
                                rope = seed.clone();
                                caret = start;
                            }
                            let begin = Instant::now();
                            rope.insert_char(caret, key);
                            caret += key.len_utf8();
                            let result = replay(black_box(&rope), caret, &history, path);
                            drop(black_box(result));
                            let ns = begin.elapsed().as_nanos();
                            if round >= 2 {
                                times[index].push(ns);
                            } else if path == Path::Current {
                                let text = rope.to_string();
                                let token = parse(&text, caret);
                                assert!(input::may_suggest(&rope, caret) || token.is_none());
                                let old = replay(&rope, caret, &history, Path::Original);
                                assert_eq!(old, replay(&rope, caret, &history, Path::Previous));
                                assert_eq!(old, replay(&rope, caret, &history, Path::Current));
                                match case {
                                    "material" => assert_eq!(old.0, Some("资料".len())),
                                    "skill" => {
                                        assert_eq!(token.unwrap().trigger, Trigger::Mention('$'))
                                    }
                                    "bold" | "command" => assert!(!old.2.is_empty()),
                                    _ => assert!(old.2.is_empty() && token.is_none()),
                                }
                            }
                        }
                    }
                }
                for samples in &mut times {
                    samples.sort_unstable();
                }
                let [old, previous, new] = times;
                let mid = old.len() / 2 - 1;
                let tail = old.len() * 95 / 100 - 1;
                println!(
                    "{shape},{case},{n},{},{},{},{},{},{},{}",
                    body.len(),
                    old[mid],
                    previous[mid],
                    new[mid],
                    old[tail],
                    previous[tail],
                    new[tail]
                );
            }
        }
    }
}

// Additional stateful cases. Seed an already visible @, then time each
// transition. Cursor movement never emits an artificial Change.
fn material_sequence(body: &str, shape: &str, case: &str, n: usize, history: &History) {
    let seed = match case {
        "typing" => format!("{body} @"),
        "motion" => format!("{body} @资料"),
        _ => format!("{body}\n~~~rs\n代码\n~~~\n @资料"),
    };
    let close = seed.rfind("~~~").unwrap_or(0);
    let seed = Rope::from(seed.as_str());
    let mut times = [vec![], vec![]];
    for round in 0..ROUNDS + 2 {
        for index in [round % 2, 1 - round % 2] {
            let mut rope = seed.clone();
            let cache = material::Cache::default();
            let mut saved = None;
            if index == 1 {
                black_box(cache.probe(&rope, rope.len(), 0, 0));
            } else {
                saved = previous(&rope, rope.len());
            }
            for i in 0..KEYS {
                let start = Instant::now();
                let len = rope.len();
                let (caret, version) = match case {
                    "typing" => {
                        rope.insert_char(len, '文');
                        if index == 1 {
                            cache.advance(i as u64, i + 1, rope.len(), len, len, len + 3);
                        }
                        (rope.len(), i + 1)
                    }
                    "motion" => (if i % 2 == 0 { len - 3 } else { len }, 0),
                    _ => {
                        rope.remove(close..close + 3);
                        rope.insert(close, if i % 2 == 0 { "xxx" } else { "~~~" });
                        if index == 1 {
                            cache.advance(i as u64, i + 1, len, close, close + 3, close + 3);
                        }
                        (len, i + 1)
                    }
                };
                let actual = if index == 1 {
                    if case != "motion" && input::may_prepare(&rope, caret) {
                        black_box(cache.probe(&rope, caret, version as u64, version));
                    }
                    if input::automatic(&rope, caret) {
                        if let Some(s) = rope.as_str() {
                            match parse(s, caret) {
                                Some(token) if token.trigger == Trigger::Mention('@') => {
                                    Some(Cow::Borrowed(token.query))
                                }
                                _ => {
                                    black_box(syntax::suggestions(s, caret));
                                    None
                                }
                            }
                        } else {
                            match cache.probe(&rope, caret, version as u64, version) {
                                Probe::Query(query) => Some(Cow::Owned(query)),
                                Probe::Suppressed => None,
                                Probe::Fallback => {
                                    let text = draft_text(&rope);
                                    black_box(options(&text, caret, history, true));
                                    None
                                }
                            }
                        }
                    } else {
                        None
                    }
                } else {
                    if case != "motion" {
                        saved = previous(&rope, caret);
                    }
                    if let Some((source, query)) = &saved
                        && caret == rope.len()
                        && &rope == source
                    {
                        black_box(query);
                        Some(Cow::Borrowed(query.as_ref()))
                    } else if input::automatic(&rope, caret) {
                        let text = draft_text(&rope);
                        black_box(options(&text, caret, history, true));
                        None
                    } else {
                        None
                    }
                };
                let ns = start.elapsed().as_nanos();
                if round < 2 {
                    assert_eq!(
                        actual.as_deref(),
                        prepare(&rope.to_string(), caret).as_deref(),
                        "{shape}/{case}/{i}"
                    );
                } else {
                    times[index].push(ns);
                }
                black_box(actual);
            }
        }
    }
    for samples in &mut times {
        samples.sort_unstable();
    }
    let [old, new] = times;
    let mid = old.len() / 2 - 1;
    let tail = old.len() * 95 / 100 - 1;
    println!(
        "{shape},{case},{n},{},,{},{},,{},{}",
        body.len(),
        old[mid],
        new[mid],
        old[tail],
        new[tail]
    );
}
