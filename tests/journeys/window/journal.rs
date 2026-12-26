//! Use the same calendar date across scopes and scales. Only the public CLI
//! observes saved pages, older revisions and links created by the desktop.
use super::*;

pub(super) fn run(ws: &Workspace, binary: &Path) -> Result<()> {
    ws.cli(&["workspace", "init", "工作室"])?;
    let _daemon = ws.start()?;
    let scope: Value = serde_json::from_str(&ws.cli(&["workspace", "scope", "阅读"])?)?;
    let child = text(&scope["created"][0])?;
    let snapshot =
        || -> Result<Value> { Ok(serde_json::from_str(&ws.cli(&["workspace", "show"])?)?) };
    let read = |id: &str| ws.cli(&["workspace", "resource", "read", id]);
    let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
    let select = |key: &str| -> Result<()> {
        win.key(key)?;
        // The room can paint its controls before the requested page arrives.
        thread::sleep(Duration::from_millis(150));
        win.title(if key == "ctrl+s" {
            "目录与集合"
        } else {
            "手账"
        })
    };
    let save = |key: &str, content: &str, seq: u64| -> Result<()> {
        win.key(key)?;
        win.paste(content)?;
        win.key("ctrl+Return")?;
        poll("single journal commit", || {
            Ok(snapshot()?["cursor"]["seq"] == seq)
        })
        .with_context(|| format!("saving {content:?} at {seq}"))?;
        win.title("手账")?;
        thread::sleep(Duration::from_millis(150));
        Ok(())
    };
    select("ctrl+s")?;
    select("b")?;
    let root_note = "# 随手记\n\n先收集问题。";
    save("i", root_note, 2)?;
    let root = snapshot()?;
    let root_id = text(&root["resources"][0]["id"])?;
    ensure!(
        root["resources"][0]["home"] == root["cursor"]["root"] && read(root_id)? == root_note,
        "wrong root journal"
    );
    select("Down")?;
    win.window_title(&win.window, "手账", Some("工作室 / 阅读"))?;
    win.key("alt+Left")?;
    win.window_title(&win.window, "手账", Some("工作室"))?;
    win.key("alt+Right")?;
    win.window_title(&win.window, "手账", Some("工作室 / 阅读"))?;
    // The logo is a navigation target, including when reading a child.
    // Opening Home or going Back must not publish a Markdown revision.
    win.click("26", "22")?;
    win.window_title(&win.window, "手账", Some("工作室"))?;
    win.key("alt+Left")?;
    win.window_title(&win.window, "手账", Some("工作室 / 阅读"))?;
    ensure!(
        snapshot()?["cursor"] == root["cursor"],
        "opening Home changed the workspace"
    );
    let idea = "# 两本书的分歧\n\n- 对照原文\n- 整理出处";
    save("i", idea, 3)?;
    let notes = snapshot()?;
    let source = list(&notes["resources"])?
        .iter()
        .find(|r| r["home"] == child)
        .context("missing child journal")?;
    let id = text(&source["id"])?;
    ensure!(
        id != root_id && read(id)? == idea && list(&notes["relations"])?.is_empty(),
        "private journal replaced the root page or became a Scope description"
    );
    let title = "核对两书的引文";
    save("w", title, 4)?;
    let linked = snapshot()?;
    let item = &linked["items"][0];
    let link = &linked["relations"][0];
    ensure!(
        list(&linked["items"])?.len() == 1
            && item["home"] == child
            && item["title"] == title
            && list(&linked["relations"])?.len() == 1
            && link["kind"] == "describes"
            && link["source"] == item["id"]
            && link["target"] == id
            && linked["resources"] == notes["resources"]
            && read(id)? == idea,
        "creating work must preserve its source and commit the link with the work"
    );

    // Write the same kind of page at every scale so a missing scale in the
    // page identity cannot pass just because plan and review are distinct.
    let plans = [
        ("5", "本周通读"),
        ("6", "本月整理"),
        ("7", "全年选书"),
        ("4", "今天摘录"),
    ];
    for (seq, (key, plan)) in (5..).zip(plans) {
        select(key)?;
        save("p", plan, seq)?;
    }
    let review = "出处已补齐，明天比较译本。";
    save("r", review, 9)?;
    let revised = "# 两本书的分歧\n\n补充版本信息。";
    save("e", revised, 10)?;
    // Same date and heading, different resource. A Markdown rule, comment
    // and fenced heading in the body are ordinary text, never a separator.
    let second = "# 两本书的分歧\n\n---\n\n<!-- entry -->\n\n```md\n# 原话\n```";
    save("i", second, 11)?;
    let after_second = snapshot()?;
    let second_page = list(&after_second["resources"])?
        .iter()
        .find(|r| text(&r["id"]).is_ok_and(|new_id| read(new_id).is_ok_and(|body| body == second)))
        .context("second entry was not an independent Markdown resource")?;
    let second_id = text(&second_page["id"])?;
    ensure!(
        read(id)? == revised && second_id != id && second_page["home"] == child,
        "another entry replaced the edited note"
    );
    // Open the latest entry as a document. Reading, viewing references and
    // discarding an unsaved edit must leave both same-title records untouched.
    select("o")?;
    for key in ["F4", "F4", "g", "g", "e"] {
        win.key(key)?;
    }
    win.paste("# 未保存的修改")?;
    win.key("Escape")?;
    win.key("Escape")?;
    win.key("x")?;
    ensure!(
        snapshot()? == after_second && read(second_id)? == second && read(id)? == revised,
        "document navigation or draft dismissal published a revision"
    );
    select("bracketright")?;
    select("bracketleft")?;
    select("Up")?;
    win.window_title(&win.window, "手账", Some("工作室"))?;
    win.quit_with("ctrl+q")?;

    // Rediscover the date from inventory after restart. Editing the latest
    // entry must preserve the first entry and its source link.
    let reopened = Window::open(ws, binary, &["--timezone", "UTC"])?;
    reopened.key("ctrl+s")?;
    reopened.title("目录与集合")?;
    reopened.key("b")?;
    reopened.title("手账")?;
    reopened.key("Down")?;
    reopened.window_title(&reopened.window, "手账", Some("工作室 / 阅读"))?;
    thread::sleep(Duration::from_millis(180));
    reopened.key("e")?;
    let updated = format!("{second}\n\n第二篇补记。");
    // The added line can be below the editor viewport. Verify the actual
    // selection on both sides of the paste, even if the frame barely changes.
    reopened.xdo(&["key", "--delay", "45", "ctrl+a", "ctrl+c"])?;
    poll("reopened journal selection", || {
        reopened.clipboard_matches(second)
    })?;
    let mut owner = reopened.set_clipboard(&updated)?;
    reopened.xdo(&["key", "--delay", "45", "ctrl+v", "ctrl+a", "ctrl+c"])?;
    // A read while xclip still owns CLIPBOARD would echo our own test input.
    poll("journal editor clipboard ownership", || {
        Ok(owner.0.try_wait()?.is_some())
    })?;
    poll("updated journal selection", || {
        reopened.clipboard_matches(&updated)
    })?;
    reopened.key("ctrl+Return")?;
    poll("editing the latest entry after restart", || {
        Ok(snapshot()?["cursor"]["seq"] == 12)
    })?;
    reopened.quit_with("ctrl+q")?;
    ensure!(
        read(second_id)? == updated && read(id)? == revised,
        "restart lost the current entry or overwrote another"
    );
    let state = snapshot()?;
    let mut pages = Vec::new();
    for doc in list(&state["resources"])? {
        let page = text(&doc["id"])?;
        ensure!(doc["media"] == "text/markdown", "non-Markdown journal page");
        if page == root_id {
            ensure!(doc == &root["resources"][0], "root page changed");
            continue;
        }
        ensure!(doc["home"] == child, "page escaped the child Scope");
        if page == id {
            ensure!(
                doc["rev"] == 2 && doc["revision"] != source["revision"],
                "missing second revision"
            );
        }
        pages.push(read(page)?);
    }
    let mut expected: Vec<_> = plans.into_iter().map(|(_, plan)| plan.to_owned()).collect();
    expected.extend([review.to_owned(), revised.to_owned(), updated]);
    pages.sort();
    expected.sort();
    ensure!(
        pages == expected
            && state["cursor"]["seq"] == 12
            && state["relations"] == linked["relations"]
            && read(root_id)? == root_note
            && read(id)? == revised
            && ws.cli(&[
                "workspace",
                "resource",
                "read",
                id,
                "--revision",
                text(&source["revision"])?
            ])? == idea,
        "scale, page kind, scope or source revision lost: {pages:?}"
    );
    Ok(())
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn lookup_opens_unread_text_and_preserves_a_concurrent_edit() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "资料查找"])?;
        let _daemon = ws.start()?;
        let created: Value = serde_json::from_str(&ws.input(
            &["workspace", "resource", "put"],
            Some("# 名录\n仅正文命中"),
        )?)?;
        let id = text(&created["created"][0])?;
        let read = || ws.cli(&["workspace", "resource", "read", id]);
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.key("ctrl+k")?;
        win.paste("仅正文命中")?;
        win.key("Return")?;
        win.title("手账")?;
        thread::sleep(Duration::from_millis(200));
        win.key("e")?;
        let first = "# 名录\n核对后保存";
        win.paste(first)?;
        ws.cli(&["add", "无关工作"])?;
        win.key("ctrl+Return")?;
        poll("unrelated work should not block saving a note", || {
            Ok(read()? == first)
        })?;
        thread::sleep(Duration::from_millis(250));
        win.key("e")?;
        let second = "# 名录\n有冲突的本地草稿";
        win.paste(second)?;
        let state: Value = serde_json::from_str(&ws.cli(&["workspace", "show"])?)?;
        let revision = text(&state["resources"][0]["revision"])?;
        let theirs = "# 名录\n另一窗口已保存";
        ws.input(
            &[
                "workspace",
                "resource",
                "put",
                "--id",
                id,
                "--revision",
                revision,
            ],
            Some(theirs),
        )?;
        win.xdo(&["key", "ctrl+Return"])?;
        thread::sleep(Duration::from_millis(650));
        ensure!(read()? == theirs, "the editor overwrote a newer revision");
        win.xdo(&["key", "--delay", "45", "ctrl+a", "ctrl+c"])?;
        poll("conflicting draft must stay selectable", || {
            win.clipboard_matches(second)
        })?;
        win.key("Escape")?;
        win.key("Escape")?;
        win.quit_with("ctrl+q")
    })
}
