use super::*;
use input::{Trigger, parse};

#[test]
fn completion_targets_only_the_unicode_token_next_to_the_caret() {
    let prefix = "说明：请核对@操作";
    let line = format!("{prefix}，保留这一段");
    let m = parse(&line, prefix.len()).unwrap();
    assert_eq!(m.trigger, Trigger::Mention('@'));
    assert_eq!(&line[m.range.clone()], "@操作");
    assert_eq!(m.query, "操作");
    assert_eq!(
        parse("请看 $plan", "请看 $plan".len()).unwrap().trigger,
        Trigger::Mention('$')
    );
    assert!(parse(&line, 1).is_none());
    for (text, caret) in [
        ("@notes.md", 6),
        ("$x$", 2),
        ("@dst/name", 4),
        ("@hello.world", 3),
        ("@abc", 1),
    ] {
        assert!(parse(text, caret).is_none());
    }
    let cmd = "  /foc  保留标题";
    let t = parse(cmd, 6).unwrap();
    assert_eq!(t.trigger, Trigger::Command);
    assert_eq!(&cmd[t.range], "/foc");
    let arg = " /focus  操作系统";
    let t = parse(arg, arg.len()).unwrap();
    assert_eq!(t.trigger, Trigger::Argument("/focus"));
    assert_eq!(&arg[t.range], "操作系统");
}

#[test]
fn code_literals_mail_paths_escapes_and_prices_do_not_become_mentions() {
    for x in [
        "mail@example.com",
        "foo@bar",
        "test@",
        "a$var",
        r"\@note",
        "$100",
        "$$",
        "$x$",
        "$x+y$",
        "/tmp/file",
        "https://a/b",
        "draft /ask",
        "`code @notice",
        "```rust\n@foo",
        "~~~md\n/fo",
        "    @comment",
        "执行：`/time`",
    ] {
        assert!(parse(x, x.len()).is_none(), "{x:?}");
    }
    let text = "```text\n@ignore\n```\n看看 @资料";
    assert_eq!(parse(text, text.len()).unwrap().query, "资料");
}

#[test]
fn command_menu_ranks_keywords_and_never_grants_sharing() {
    let first = |x: &str| commands(x).into_iter().next().map(|i| i.0);
    assert_eq!(first("/"), Some("/today"));
    assert_eq!(first("/截止"), Some("/due "));
    assert_eq!(first("/时间"), Some("/time "));
    assert_eq!(first("/TOD"), Some("/today"));
    assert_eq!(first("/scop"), Some("/scope "));
    assert_eq!(first("/today"), None);
    assert_eq!(first("/ask --f"), None);
    assert_eq!(first("/not-a-command"), None);
    assert!(commands("/").iter().all(|c| !c.0.contains("--focus")));
}

#[test]
fn short_command_keys_match_prefixes_even_when_an_agent_command_is_unavailable() {
    for key in ["ag", "bt", "us", "sa", "fo"] {
        let prefix = format!("/{key}");
        let expected: Vec<_> = PROMPTS
            .iter()
            .copied()
            .filter(|(name, _)| name.starts_with(&prefix))
            .collect();
        assert_eq!(commands(&prefix.to_uppercase()), expected, "{prefix}");
    }
    assert_eq!(commands("/量")[0].0, "/usage");
    assert_eq!(commands("/sage")[0].0, "/usage");
}

#[test]
fn markdown_completions_preserve_newlines_and_place_the_caret_in_the_body() {
    for (prefix, wanted, after) in [
        ("说明\r\n```ru", "说明\r\n```rust\r\n\r\n```", "\r\n```"),
        ("- [", "- [ ] ", ""),
        ("给出 **", "给出 ****", "**"),
        ("详见 [](", "详见 []()", ")"),
    ] {
        let pick = syntax::suggestions(prefix, prefix.len()).remove(0);
        let (mut line, mut caret) = (prefix.to_owned(), 0);
        if let Action::Insert {
            range,
            value,
            cursor,
        } = pick.action
        {
            caret = range.start + cursor;
            line.replace_range(range, &value);
        }
        assert_eq!(line, wanted);
        assert_eq!(&line[caret..], after);
    }
    let opened = "```rs\nlet s = 0;\n```";
    let Action::Insert { value, .. } = syntax::suggestions(opened, 5).remove(0).action else {
        panic!()
    };
    assert_eq!(value, "```rust");
}

#[test]
fn recall_suggests_a_recent_plain_prompt_but_never_a_private_command_or_another_draft() {
    let mut history = history::Recall::<()>::default();
    for txt in [
        "明天需要复习概率论吗",
        "明天需要复习操作系统吗",
        "/ask --focus 明天",
        "明天\n完整粘贴材料",
    ] {
        history.record(history::Snapshot::caret(txt.to_string(), txt.len()));
    }
    assert_eq!(history.continuation("明天"), Some("明天需要复习操作系统吗"));
    assert_eq!(history.continuation("明"), None);
    assert_eq!(history.continuation("/ask"), None);
    assert_eq!(history.continuation("完整"), None);
}

#[test]
fn command_menu_recognizes_local_pickers_and_normalizes_case() {
    assert_eq!(commands("/TODAY")[0].0, "/today");
    assert!(
        commands("/a")
            .iter()
            .all(|(name, _)| name.starts_with("/a"))
    );
    for (q, command) in [
        ("/用量", "/usage"),
        ("/材料", "/attach"),
        ("/模型", "/model"),
    ] {
        assert_eq!(commands(q).first().map(|p| p.0), Some(command));
        assert!(commands(command).is_empty());
    }
    #[cfg(all(feature = "team", target_os = "linux"))]
    assert_eq!(commands("/技能")[0].0, "/skills");
}

#[test]
fn suggest_suffix_from_draft_without_inferring_access_to_other_material() {
    let prompt = "请帮我核对";
    let mut ctx = prose::Context::default();
    let pick = ctx.continue_phrase(prompt).unwrap();
    assert!(!pick.contains("材料") && !pick.contains("所附"));
    ctx.materials = true;
    let pick = ctx.continue_phrase(prompt).unwrap();
    assert!(pick.contains("材料") && !pick.starts_with("请帮我"));
    ctx.work = true;
    assert!(ctx.continue_phrase("总结").is_some());
    assert!(ctx.continue_phrase("继续").is_none());
    ctx.reply = true;
    assert!(ctx.continue_phrase("继续").is_some());
    for line in [
        "/time",
        "/ask 继续",
        "工作中的总结",
        "请帮我核对。",
        "请",
        "你好",
        "示例\n总结",
    ] {
        assert!(ctx.continue_phrase(line).is_none());
    }
    ctx.local = true;
    assert!(ctx.continue_phrase(prompt).is_none());
}

#[test]
fn navigation_follows_the_actual_row_or_requires_a_fresh_choice() {
    let item = |key: &str| Item {
        title: "同名".into(),
        detail: "工作".into(),
        action: Action::Mention {
            sigil: '@',
            key: key.into(),
        },
    };
    let mut state = State::default();
    let rows = vec![item("a:0"), item("a:1")];
    assert_eq!(state.position(&rows), Some(0));
    state.selected = Some(rows[1].clone());
    assert_eq!(state.position(&rows), Some(1));
    assert_eq!(state.position(&[item("a:1"), item("a:0")]), Some(0));
    assert_eq!(state.position(&[item("b:0"), item("b:1")]), None);
    assert_eq!(state.position(&[]), None);
}

#[test]
fn plain_long_drafts_skip_automatic_menus_but_keep_history_boundaries() {
    let long = "普通正文".repeat(4096);
    let rope = Rope::from(long.as_str());
    assert!(!input::may_suggest(&rope, long.len()));
    assert!(!input::may_suggest(&rope, long.len() / 2));
    assert_eq!(input::nearby_sigil(&rope, long.len()), None);
    assert!(matches!(
        draft_text(&Rope::from("普通正文")),
        Cow::Borrowed(_)
    ));
    let prefix = "a".repeat(511);
    let entry = format!("{prefix}b");
    let mut history = history::Recall::<()>::default();
    history.record(history::Snapshot::caret(entry.clone(), entry.len()));
    assert!(input::may_suggest(
        &Rope::from(prefix.as_str()),
        prefix.len()
    ));
    assert_eq!(history.continuation(&prefix), Some(entry.as_str()));
    assert!(!input::may_suggest(
        &Rope::from(entry.as_str()),
        entry.len()
    ));
}

#[test]
fn sigil_window_crosses_chunks_and_counts_bytes_even_inside_unicode() {
    let lead = "中文".repeat(1024);
    for sigil in ['@', '$'] {
        let query = format!("{}a", "材".repeat(341));
        let prefix = format!("{lead} {sigil}{query}");
        let text = format!("{prefix}，保留");
        let rope = Rope::from(text.as_str());
        assert_eq!(input::nearby_sigil(&rope, prefix.len()), Some(sigil as u8));
        assert!(input::may_suggest(&rope, prefix.len()));
        let token = parse(&text, prefix.len()).unwrap();
        assert_eq!(token.trigger, Trigger::Mention(sigil));
        assert_eq!(token.query, query);
        let over = format!("{prefix}a");
        assert_eq!(
            input::nearby_sigil(&Rope::from(over.as_str()), over.len()),
            None
        );
        assert!(parse(&over, over.len()).is_none());
    }
}

#[test]
fn long_draft_filter_preserves_commands_and_markdown_at_the_caret() {
    let lead = "正文".repeat(500);
    let command = format!("{} /fo", "　".repeat(1000));
    let invoked = format!("{command}cus {lead}");
    let caret = command.len();
    assert!(input::may_suggest(&Rope::from(invoked.as_str()), caret));
    let token = parse(&invoked, caret).unwrap();
    assert_eq!(&invoked[token.range], "/focus");
    assert!(input::may_suggest(
        &Rope::from(invoked.as_str()),
        invoked.len()
    ));
    for end in [
        "- [", "* [", "[](", "![", "[[", "**", "~~", "==", "$$", "   ```ru", "~~~py",
    ] {
        let prefix = format!("{lead}\r\n{end}");
        let text = format!("{prefix}\r\n保留");
        assert!(
            input::may_suggest(&Rope::from(text.as_str()), prefix.len()),
            "{end}"
        );
        assert!(
            !syntax::suggestions(&text, prefix.len()).is_empty(),
            "{end}"
        );
    }
}

#[test]
fn short_middle_edits_preserve_local_triggers_and_utf8_boundaries() {
    for (text, caret) in [
        ("正文，保留", 6),
        ("@材，保留", 4),
        ("$pl 继续", 3),
        ("/fo 继续", 3),
        ("** 继续", 2),
    ] {
        let rope = Rope::from(text);
        assert!(input::automatic(&rope, caret));
        assert_eq!(input::may_prepare(&rope, caret), text.starts_with('@'));
    }
    assert!(!input::automatic(&Rope::from("文"), 1));
    assert!(!input::automatic(&Rope::from("文"), 4));
}

#[test]
fn prepared_material_query_requires_identical_text_and_caret() {
    use material::{Cache, Probe};
    let prefix = format!("{} @资料", "正文".repeat(1000));
    let text = format!("{prefix}，保留");
    let caret = prefix.len();
    let cache = Cache::default();
    let rope = Rope::from(text.as_str());
    assert_eq!(cache.probe(&rope, caret, 0, 0), Probe::Query("资料".into()));
    assert_ne!(
        cache.probe(&rope, text.len(), 0, 0),
        Probe::Query("资料".into())
    );
    for (i, replaced) in [
        text.replace("资料", "其他"),
        text.replace("，", "续"),
        text.replacen("正文", "`字ab", 1),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(text.len(), replaced.len());
        let got = cache.probe(&Rope::from(replaced.as_str()), caret, 0, i + 1);
        let expected = parse(&replaced, caret).map(|t| Probe::Query(t.query.to_owned()));
        assert_eq!(matches!(got, Probe::Query(_)), expected.is_some());
        if let Some(expected) = expected {
            assert_eq!(got, expected);
        }
    }
}
