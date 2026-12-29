//! Local, explicitly selected, ephemeral snapshots.
//! The picker, clipboard and deliberate previews use the same authorization.
//! A long-running decoder never fills a different conversation.
use super::*;
use anyhow::{Context as _, Result, bail, ensure};
use gpui_kit::{ClipboardEntry, Image, ImageFormat, img};
use mcbtodo_client::desk::TurnAttachment;
use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
use std::{
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
};

pub(super) mod gallery;
pub(super) mod project;
mod selection;
mod view;

// Keep a snapshot for a *definite* pre-dispatch refusal. Never reread a
// selected file on retry, and never infer permission from an old receipt.
pub(in crate::desk) struct FileRecovery {
    recipient: Recipient,
    files: Vec<TurnAttachment>,
}

impl TurnState {
    pub(in crate::desk) fn hold_files(&mut self, desk: &Desk, files: &[TurnAttachment]) {
        self.recovery = (!files.is_empty()).then(|| FileRecovery {
            recipient: Recipient::current(desk),
            files: files.to_vec(),
        });
    }

    pub(in crate::desk) fn settle_files(&mut self, unknown: bool) {
        if !self.can_recover(unknown) {
            self.recovery = None;
        }
    }
}

impl Workbench {
    pub(in crate::desk::ui) fn offer_files(&self, receipt: &TurnReceipt) -> bool {
        !self.read_denied
            && self.offline.is_none()
            && self.materials.pending.is_none()
            && receipt.state.can_recover(receipt.plan_unknown)
            && receipt.state.recovery.as_ref().is_some_and(|saved| {
                saved.recipient == Recipient::current(&self.shown)
                    && self.shown.check_attachments(&saved.files).is_ok()
            })
    }

    pub(in crate::desk::ui) fn take_recovery(&mut self, with_files: bool) -> bool {
        let Some(turn) = &self.last_turn else {
            return false;
        };
        if with_files && !self.offer_files(turn) {
            return false;
        }
        if let Some(saved) = self
            .last_turn
            .as_mut()
            .and_then(|r| r.state.recovery.take())
            && with_files
        {
            self.materials.recipient = Some(saved.recipient);
            self.materials.files = saved.files.into_iter().map(FilePart::new).collect();
        }
        true
    }
}

#[derive(Clone)]
pub(super) struct FilePart {
    pub(super) key: Id,
    data: TurnAttachment,
    thumbnail: Option<Arc<Image>>,
}

impl FilePart {
    fn new(data: TurnAttachment) -> Self {
        let thumbnail = data
            .as_png()
            .map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec())));
        Self {
            key: Id::new_v4(),
            data,
            thumbnail,
        }
    }

    fn label(&self) -> String {
        if let Some((w, h)) = self.data.dimensions() {
            format!("图片 · {w} × {h}")
        } else {
            self.data.as_text().expect("text").0.to_owned()
        }
    }
}

fn file_question(line: &str, agent: &str) -> Result<(), &'static str> {
    if line.trim().is_empty() || line.trim_start().starts_with('/') {
        Err("文件仅附在普通提问中。执行命令前请先移除文件。")
    } else if agent == "local" {
        Err("本机记录不保存文件。请先选择接收程序。")
    } else {
        Ok(())
    }
}

impl Materials {
    pub(in crate::desk) fn files(&self) -> Vec<TurnAttachment> {
        self.files.iter().map(|m| m.data.clone()).collect()
    }
    pub(super) fn verify_files(&self, line: &str, desk: &Desk) -> Result<(), &'static str> {
        if !self.files.is_empty() {
            file_question(line, desk.agent_name())?;
            if desk.check_attachments(&self.files()).is_err() {
                return Err("当前接收方不支持这些附件，请核对程序和权限。");
            }
        }
        Ok(())
    }
    fn remove_file(&mut self, key: Id) {
        self.files.retain(|f| f.key != key);
        self.preview = None;
        self.warning = None;
        if self.is_empty() {
            self.recipient = None;
        }
    }
}

fn picture_kind(path: &Path) -> Result<bool> {
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let picture = match ext.as_str() {
        "png" => true,
        #[cfg(feature = "team")]
        "jpg" | "jpeg" => true,
        "txt" | "md" | "markdown" | "rst" | "org" | "csv" | "tsv" | "json" | "srt" | "vtt"
        | "log" | "rs" | "py" | "ts" | "js" | "toml" | "yaml" | "yml" | "xml" | "html" | "css"
        | "diff" | "patch" => false,
        _ => bail!("请选择 PNG、可读文本、字幕或代码文件"),
    };
    Ok(picture)
}

fn load(path: &Path) -> Result<TurnAttachment> {
    ensure!(
        path.is_absolute()
            && path.components().all(|c| match c {
                Component::RootDir => true,
                Component::Normal(s) => !s.as_encoded_bytes().starts_with(b"."),
                _ => false,
            })
            && !["/dev", "/proc", "/sys"]
                .iter()
                .any(|p| path.starts_with(p)),
        "只读取明确选择的普通文件，不读取隐藏目录或系统设备"
    );
    let file = File::from(
        openat2(
            CWD,
            path,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOCTTY,
            Mode::empty(),
            ResolveFlags::NO_SYMLINKS,
        )
        .context("无法打开文件，请检查权限和符号链接")?,
    );
    snapshot(file, path)
}

fn snapshot(file: File, path: &Path) -> Result<TurnAttachment> {
    use std::os::unix::fs::MetadataExt;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("请选用 UTF-8 文件名")?;
    let picture = picture_kind(path)?;
    let limit = if picture { 8 * 1024 * 1024 } else { 48 * 1024 };
    let before = file.metadata()?;
    ensure!(
        before.is_file() && before.len() <= limit,
        "仅限普通文件。原图最多 8 MiB，文本最多 48 KiB"
    );
    let mut bytes = Vec::new();
    (&file).take(limit + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    ensure!(
        before.len() == bytes.len() as u64
            && after.len() == before.len()
            && before.ctime() == after.ctime()
            && before.ctime_nsec() == after.ctime_nsec(),
        "读取时文件已变化，请重新选择"
    );
    if picture {
        return picture_data(&bytes);
    }
    TurnAttachment::text(
        name,
        std::str::from_utf8(&bytes).context("请选择 UTF-8 文本")?,
    )
}

fn picture_data(bytes: &[u8]) -> Result<TurnAttachment> {
    #[cfg(feature = "team")]
    if bytes.starts_with(b"\xff\xd8\xff") {
        use image::ImageDecoder as _;
        use std::io::Cursor;
        ensure!(bytes.len() <= 8 * 1024 * 1024, "原图最多 8 MiB");
        let mut decoder = image::codecs::jpeg::JpegDecoder::new(Cursor::new(bytes))?;
        let (width, height) = decoder.dimensions();
        ensure!(
            width <= 8192 && height <= 8192 && width.saturating_mul(height) <= 12_000_000,
            "图片尺寸过大，请裁剪后重试"
        );
        let orientation = decoder.orientation()?;
        let mut decoded = image::DynamicImage::from_decoder(decoder)?;
        decoded.apply_orientation(orientation);
        let mut output = Cursor::new(Vec::new());
        decoded.write_to(&mut output, image::ImageFormat::Png)?;
        return TurnAttachment::png(&output.into_inner());
    }
    TurnAttachment::png(bytes)
}

#[cfg(test)]
mod tests;
