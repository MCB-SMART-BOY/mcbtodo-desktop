use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::Path,
};

pub const LIMIT: u64 = 256 * 1024 * 1024;
pub const INPUT: &str = "workspace.in.tar";
pub const OUTPUT: &str = "workspace.out.tar";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Gate,
    Lab,
    Backup,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Prepare,
    Import,
    Confirm,
    Cancel,
    Backup,
    Lab,
}
impl Op {
    pub fn request(
        self,
        token: Option<&str>,
        pending: Option<&str>,
        history: bool,
    ) -> Result<String> {
        let op = match self {
            Self::Prepare => "prepare",
            Self::Confirm => "confirm",
            Self::Import => "import",
            Self::Cancel => "cancel",
            Self::Backup => "backup",
            Self::Lab => "export_lab",
        };
        ensure!(
            matches!(self, Self::Confirm | Self::Cancel) == token.is_some(),
            "unexpected challenge"
        );
        let mut request = json!({"op":op});
        if let Some(token) = token {
            ensure!(!token.is_empty());
            request["token"] = json!(token);
        }
        if self.needs_preferences() {
            request["pending"] = json!(pending);
            request["has_history"] = json!(history);
        }
        Ok(serde_json::to_string(&request)?)
    }
    pub fn needs_preferences(self) -> bool {
        matches!(self, Self::Prepare | Self::Import | Self::Confirm)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Check(Op, Option<String>),
    Open(bool),
    Choose,
    Review {
        message: String,
        token: String,
        imported: bool,
    },
    Prompt,
    Pick,
    DiscardQuestion,
    Discard,
    Failed(String),
    Saved(String, Option<u64>),
    Close,
    Fatal,
}
pub struct Panel {
    pub title: &'static str,
    pub message: String,
    pub actions: Vec<(&'static str, Action)>,
}
impl Panel {
    pub fn new(
        title: &'static str,
        message: impl Into<String>,
        actions: Vec<(&'static str, Action)>,
    ) -> Self {
        Self {
            title,
            message: message.into(),
            actions,
        }
    }
    pub fn checking() -> Self {
        Self::new("mcbtodo", "正在核对本机工作区…", vec![])
    }
}
pub fn panel(action: Action, flow: Flow, staged: bool) -> Result<Panel> {
    use Action::*;
    Ok(match action {
        Choose if flow == Flow::Gate => Panel::new(
            "开始使用 mcbtodo",
            "本机尚未建立工作区。如需恢复正式版备份，或从预览版、Desktop Lab 迁入，请先选择「导入工作区」。已有工作区不能被导入覆盖。",
            vec![
                ("新建本地工作区", Open(true)),
                ("导入工作区", Pick),
                ("关闭", Close),
            ],
        ),
        Review {
            message,
            token,
            imported,
        } if flow == Flow::Gate => {
            let mut buttons = vec![
                ("确认使用副本", Check(Op::Confirm, Some(token.clone()))),
                ("稍后核对", Close),
            ];
            if imported {
                buttons.push(("取消导入", Check(Op::Cancel, Some(token))));
            }
            Panel::new(
                if imported {
                    "核对导入副本"
                } else {
                    "核对旧版工作区"
                },
                message,
                buttons,
            )
        }
        Prompt if flow == Flow::Lab => Panel::new(
            "迁出 mcbtodo Lab 工作区",
            "将核对并导出本机工作区，原库会保留。导出文件没有加密，请选择可信的本地位置。导出后，在正式版首次打开时选择「导入工作区」。",
            vec![("选择保存位置", Pick), ("关闭", Close)],
        ),
        Prompt if flow == Flow::Backup => Panel::new(
            "备份本机工作区",
            "保存整个本机工作区，包括已保存的工作、历史、回执、成员和授权记录、资源、工作区内文件，以及已有的迁移核对记录和旧请求原文。\n\n不包含未提交的界面草稿、应用设置或设备登录文件。请先核对待确认的操作。备份不会重发请求。\n\n文件未加密，最大 256 MiB。请在可信的本地位置新建文件，保存后将回读并核对摘要。",
            vec![("选择保存位置", Pick), ("取消", Close)],
        ),
        DiscardQuestion if flow == Flow::Gate && staged => Panel::new(
            "放弃未完成的导入？",
            "仅移除应用内的导入临时文件。请先确认你仍保留原导出文件。",
            vec![("移除暂存", Discard), ("保留", Close)],
        ),
        Saved(digest, Some(n)) if flow == Flow::Backup => Panel::new(
            "已回读并核对备份",
            format!(
                "共 {n} 项工作。请另行保存摘要。全新安装时先选择「导入工作区」，核对摘要后再恢复。\n\nSHA-256\n{digest}"
            ),
            vec![("完成", Close)],
        ),
        Saved(digest, None) if flow == Flow::Lab => Panel::new(
            "已回读并核对导出文件",
            format!("请先在正式版核对工作区，再决定是否保留 Lab。\n\nSHA-256\n{digest}"),
            vec![("关闭", Close)],
        ),
        Failed(detail) => match flow {
            Flow::Gate => {
                let mut buttons = vec![("重新核对", Check(Op::Prepare, None)), ("关闭", Close)];
                if staged {
                    buttons.push(("放弃暂存文件", DiscardQuestion));
                }
                Panel::new("工作区尚未打开", detail, buttons)
            }
            Flow::Backup => Panel::new(
                "未能确认备份",
                format!("{detail}\n\n请保留本机工作区。不要使用未核对的文件，重试时请另建新文件。"),
                vec![("重试", Prompt), ("关闭", Close)],
            ),
            Flow::Lab => Panel::new(
                "未能确认导出",
                detail,
                vec![("重试", Prompt), ("关闭", Close)],
            ),
        },
        Fatal => Panel::new(
            "无法打开工作台",
            "请保留原应用和全部本机数据，检查存储空间并重新打开。",
            vec![("关闭", Close)],
        ),
        _ => bail!("wrong dialog for state"),
    })
}

pub fn check_reply(op: Op, response: Value, digest: Option<&str>) -> Result<Action> {
    if response["ok"] == false {
        return Ok(Action::Failed(
            response["error"].as_str().context("missing detail")?.into(),
        ));
    }
    ensure!(response["ok"] == true);
    match response["status"].as_str() {
        Some("ready") if matches!(op, Op::Prepare | Op::Confirm) => Ok(Action::Open(false)),
        Some("fresh") if matches!(op, Op::Prepare | Op::Cancel) => Ok(Action::Choose),
        Some("review") if matches!(op, Op::Prepare | Op::Import) => {
            let message = response["message"].as_str().context("missing review")?;
            let token = response["token"].as_str().context("missing token")?;
            let imported = response["imported"].as_bool().unwrap_or(false);
            ensure!(!message.is_empty() && !token.is_empty());
            if op == Op::Import {
                ensure!(
                    imported && digest.is_some() && digest == response["sha256"].as_str(),
                    "import mismatch"
                );
            }
            Ok(Action::Review {
                message: message.into(),
                token: token.into(),
                imported,
            })
        }
        _ => bail!("unexpected handoff state"),
    }
}

pub fn verify_empty_map(text: &str) -> Result<()> {
    let doc = roxmltree::Document::parse(text)?;
    let root = doc.root_element();
    ensure!(
        root.has_tag_name("map")
            && root.tag_name().namespace().is_none()
            && root.attributes().len() == 0
    );
    ensure!(
        root.children()
            .all(|n| n.is_text() && n.text().is_some_and(|t| t.trim().is_empty()))
    );
    ensure!(doc.root().children().all(|n|n.is_element() || n.is_text()&&n.text().is_some_and(|t|t.trim().is_empty())));
    Ok(())
}

pub fn copy_hash(mut input: impl Read, mut out: impl Write, limit: u64) -> Result<String> {
    let mut bytes = [0; 32768];
    let mut n = 0u64;
    let mut hash = Sha256::new();
    loop {
        let len = input.read(&mut bytes)?;
        if len == 0 {
            break;
        }
        n += len as u64;
        ensure!(n <= limit, "archive too large");
        hash.update(&bytes[..len]);
        out.write_all(&bytes[..len])?;
    }
    ensure!(n > 0, "empty archive");
    out.flush()?;
    Ok(hex::encode(hash.finalize()))
}

pub fn stage(files: &Path, document: &mut impl Document) -> Result<String> {
    let dest = files.join(INPUT);
    ensure!(matches!(dest.symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound));
    let mut temp = tempfile::NamedTempFile::new_in(files)?;
    // Do not publish an archive until the provider has also closed cleanly.
    let hash = document.read(|input| copy_hash(input, &mut temp, LIMIT))?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(dest)?;
    std::fs::File::open(files)?.sync_all()?;
    Ok(hash)
}

pub fn export_receipt(reply: &Value, flow: Flow) -> Result<(&str, Option<u64>)> {
    ensure!(matches!(flow, Flow::Lab | Flow::Backup) && reply["ok"] == true);
    let digest = reply["sha256"]
        .as_str()
        .context("missing export checksum")?;
    ensure!(
        digest.len() == 64
            && digest
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
    );
    Ok((
        digest,
        if flow == Flow::Backup {
            Some(reply["count"].as_u64().context("missing item count")?)
        } else {
            None
        },
    ))
}

/// A callback succeeds only if the provider closed the stream successfully.
/// All three accesses use the document chosen by CREATE_DOCUMENT.
pub trait Document {
    fn read<T>(&mut self, f: impl FnOnce(&mut dyn Read) -> Result<T>) -> Result<T>;
    fn write<T>(&mut self, f: impl FnOnce(&mut dyn Write) -> Result<T>) -> Result<T>;
}

pub fn send(out: &Path, document: &mut impl Document, expected: &str) -> Result<()> {
    use std::{fs::File, io};
    ensure!(out.symlink_metadata()?.is_file());
    let mut source = File::open(out)?;
    ensure!(copy_hash(&mut source, io::sink(), LIMIT)? == expected);
    document.read(|r| {
        ensure!(r.read(&mut [0])? == 0, "nonempty destination");
        Ok(())
    })?;
    std::io::Seek::rewind(&mut source)?;
    let sent = document.write(|w| copy_hash(source, w, LIMIT))?;
    ensure!(sent == expected);
    let read = document.read(|r| copy_hash(r, io::sink(), LIMIT))?;
    ensure!(read == expected);
    Ok(())
}

#[cfg(test)]
mod tests;

/// Keep extensions and Unicode names without permitting nested paths.
pub fn attachment_name(display: &str) -> String {
    let clean = display.replace(['/', '\\', '\0'], "_");
    if matches!(clean.as_str(), "" | "." | "..") {
        "attachment".into()
    } else {
        clean
    }
}

/// For text documents, unlike workspace archives, a zero-length revision is
/// valid. Read one byte beyond the expected size to reject appended data too.
pub fn export_text(
    doc: &mut impl Document,
    text: &str,
    current: impl Fn() -> bool,
    authorized: impl FnOnce() -> bool,
) -> Result<String> {
    doc.read(|r| {
        ensure!(r.read(&mut [0])? == 0, "所选文档已有内容");
        Ok(())
    })?;
    ensure!(current(), "工作台已切换，请重新选择");
    doc.write(|w| {
        // Either provider call may have blocked while access, the cursor
        // or the foreground Activity changed. Release no text before both
        // the live SDK and the Activity have been checked again.
        ensure!(current() && authorized() && current(), "授权或工作台已变化");
        w.write_all(text.as_bytes())?;
        w.flush()?;
        Ok(())
    })?;
    let expected = Sha256::digest(text.as_bytes());
    doc.read(|r| {
        let mut digest = Sha256::new();
        let mut buf = [0u8; 32768];
        let mut length = 0;
        loop {
            let count = r.read(&mut buf)?;
            if count == 0 {
                break;
            }
            length += count;
            ensure!(length <= text.len(), "回读长度异常");
            digest.update(&buf[..count]);
        }
        ensure!(
            length == text.len() && digest.finalize() == expected,
            "回读摘要不一致"
        );
        Ok(())
    })?;
    Ok(hex::encode(expected))
}

/// Only this app's temporary picker subdirectories are eligible. Never
/// traverse provider-controlled paths or remove regular files at the root.
pub fn clean_picker_cache(root: &Path) -> Result<()> {
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_str().is_some_and(|s| s.starts_with("gpui-import-"))
            && entry.file_type()?.is_dir()
        {
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

pub fn copy_attachment(
    input: &mut dyn Read,
    out: &mut dyn Write,
    remaining: &mut u64,
) -> Result<()> {
    let copied = std::io::copy(&mut input.take(*remaining + 1), out)?;
    ensure!(copied <= *remaining, "选择的文件过大");
    *remaining -= copied;
    Ok(())
}
