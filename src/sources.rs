//! The workbench owns a short-lived choice, never an addressable mail cache.
//! Reacquire a matching page and row before opening, keeping or sharing text.
use anyhow::{Context, Result, ensure};
use mcbtodo_client::{
    desk::Desk,
    vault::{Ability, Page, Position, Resource, Selection, Vault, msgvault::MsgVault},
};
use rustix::{fs::OFlags, process::getuid};
use serde::Deserialize;
use std::{
    fs::OpenOptions,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    sync::Arc,
};

#[derive(Deserialize)]
struct Source {
    #[serde(rename = "type")]
    kind: String,
    identifier: String,
}
#[derive(Deserialize)]
struct Grant {
    daemon_url: String,
    secret: String,
    sources: Vec<Source>,
}

fn delegated(path: &Path) -> Result<Grant> {
    ensure!(path.is_absolute(), "请给出本机只读委托文件的绝对路径");
    let file = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path)
        .context("无法打开本机委托文件")?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file()
            && meta.uid() == getuid().as_raw()
            && meta.mode() & 0o077 == 0
            && meta.nlink() == 1
            && meta.len() <= 65536,
        "请使用本人独有的普通文件，权限 0600，最多 64 KiB"
    );
    let mut buf = Vec::new();
    file.take(65537).read_to_end(&mut buf)?;
    ensure!(buf.len() <= 65536, "委托文件过大");
    let grant: Grant =
        serde_json::from_slice(&buf).map_err(|_| anyhow::anyhow!("无法识别 msgvault 委托 JSON"))?;
    ensure!(grant.sources.len() == 1, "请提供只授权一个来源的委托");
    Ok(grant)
}

#[derive(Clone)]
pub(crate) struct Catalog {
    pub name: String,
    provider: Arc<dyn Vault + Send + Sync>,
}
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    pub label: String,
    selection: Selection,
    page: Page,
}
pub(crate) struct Listing {
    pub rows: Vec<Choice>,
    pub next: Option<Page>,
    pub hint: String,
    pub page: Page,
    pub readable: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Review {
    pub question: String,
    pub excerpt: String,
    pub target: String,
}
impl Catalog {
    pub fn native(desk: &Desk) -> Result<Self> {
        Ok(Self {
            name: desk.scope_label(),
            provider: Arc::new(desk.resource_vault()?),
        })
    }
    pub fn mail(path: &str) -> Result<Self> {
        let grant = delegated(Path::new(path.trim()))?;
        let source = &grant.sources[0];
        let endpoint = grant
            .daemon_url
            .trim_end_matches('/')
            .strip_prefix("http://")
            .context("仅支持本机回环服务")?
            .parse()
            .context("请使用回环 IP 与端口")?;
        let mail = MsgVault::connect(endpoint, grant.secret, &source.kind, &source.identifier)?;
        Ok(Self {
            name: format!("{} · {} · {endpoint}", source.kind, source.identifier),
            provider: Arc::new(mail),
        })
    }
    pub fn list(&self, page: Page) -> Result<Listing> {
        let ops = self.provider.operations()?;
        let view = ops.catalog.require()?.resources(page)?;
        let hint = match view.position {
            Position::Live { index_state, .. } => format!(
                "实时目录 · 索引{}，本页不代表全部来件",
                index_state.unwrap_or_else(|| "状态未知".into())
            ),
            Position::Workspace(c) => {
                format!("工作区版本 {} · 另有 {} 份省略", c.sequence(), view.omitted)
            }
            _ => "请核对来源覆盖范围".into(),
        };
        Ok(Listing {
            rows: view
                .resources
                .iter()
                .map(|r| Choice {
                    label: r.label.clone(),
                    selection: r.selection().clone(),
                    page,
                })
                .collect(),
            next: view.next,
            hint,
            page,
            readable: matches!(ops.text, Ability::Available(())),
        })
    }
    fn using<T>(&self, choice: &Choice, read: impl FnOnce(&Resource) -> Result<T>) -> Result<T> {
        let ops = self.provider.operations()?;
        ops.text.require()?;
        let view = ops.catalog.require()?.resources(choice.page)?;
        let mut rows = view
            .resources
            .iter()
            .filter(|r| r.selection() == &choice.selection && r.label == choice.label);
        let item = rows.next().context("来源或资料已变化，请刷新")?;
        ensure!(rows.next().is_none(), "来源返回了重复身份");
        read(item)
    }
    pub fn read(&self, choice: &Choice) -> Result<String> {
        self.using(choice, |item| {
            let text = item.read_text()?;
            ensure!(
                text.len() <= 256 * 1024 && !text.trim().is_empty(),
                "无可读纯文本或正文超过 256 KiB"
            );
            Ok(text)
        })
    }
    pub fn review(
        &self,
        desk: &Desk,
        choice: &Choice,
        body: &str,
        excerpt: &str,
        question: &str,
        confirm: Option<(&Review, &std::sync::Weak<()>)>,
    ) -> Result<(Review, Option<String>)> {
        ensure!(!question.trim().is_empty(), "请填写本次问题");
        ensure!(
            !excerpt.trim().is_empty() && body.contains(excerpt),
            "请从原文中选一段连续文字"
        );
        self.using(choice, |item| {
            // Only local workspace and msgvault providers feed this reader.
            // Retain the original selection and re-read on every dispatch.
            ensure!(item.can_ask(), "来源未允许向 Agent 提问");
            let item = item.clone();
            let body = body.to_owned();
            let excerpt = excerpt.to_owned();
            let active = confirm.map(|(_, active)| active.clone());
            let selected = Resource::new(
                item.selection().clone(),
                item.label.clone(),
                item.media.clone(),
                move || {
                    ensure!(item.read_text()? == body, "资料已变化，请重新打开");
                    if let Some(active) = &active {
                        ensure!(active.upgrade().is_some(), "已取消本次提问");
                    }
                    Ok(excerpt.clone())
                },
            );
            let turn = desk.review_for_agent(&selected)?;
            let target = format!(
                "{} · {} · {}",
                turn.agent_name(),
                turn.model().map_or("模型由程序决定", |m| m.0),
                turn.endpoint().unwrap_or("端点由程序决定")
            );
            let review = Review {
                question: question.to_owned(),
                excerpt: turn.text().to_owned(),
                target,
            };
            let answer = if let Some((approved, active)) = confirm {
                ensure!(approved == &review, "资料、问题或接收方变化，请重新预览");
                ensure!(active.upgrade().is_some(), "已取消本次提问");
                Some(turn.ask(question)?)
            } else {
                None
            };
            Ok((review, answer))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    #[test]
    fn authorization_file_is_not_a_shared_or_redirectable_attachment() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("delegation");
        std::fs::write(&path,br#"{"daemon_url":"http://127.0.0.1:2","secret":"synthetic","sources":[{"type":"mbox","identifier":"test.invalid"}]}"#)?;
        for (mode, ok) in [(0o644, false), (0o600, true)] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))?;
            assert_eq!(delegated(&path).is_ok(), ok);
        }
        symlink(&path, dir.path().join("alias"))?;
        assert!(delegated(&dir.path().join("alias")).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "MCB_TEST_ARCHIVE_GRANT must select the isolated ten-message mbox fixture"]
    fn local_msgvault_reads_only_the_explicitly_selected_body() -> Result<()> {
        let source = Catalog::mail(&std::env::var("MCB_TEST_ARCHIVE_GRANT")?)?;
        let page = source.list(Page::new(0, 8)?)?;
        assert_eq!(page.rows.len(), 8);
        let next = source.list(page.next.context("expected a second page")?)?;
        assert_eq!(next.rows.len(), 2);
        assert!(next.next.is_none());
        let row = &next.rows[1];
        assert_eq!(row.label, "Screening room update 1");
        assert!(source.read(row)?.contains("NORTH gate"));
        let mut changed = row.clone();
        changed.label.push('!');
        assert!(source.read(&changed).is_err());
        Ok(())
    }
}
