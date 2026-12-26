//! Cosmetic data lives on this device, keyed by verified IDs, never used to log in.
use super::*;
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{Image, ImageFormat, img};
use mcbtodo_client::model::WorkspacePaths;
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read};

const TONES: [u32; 8] = [
    0x2479db, 0x725bd3, 0x077e79, 0xb9486e, 0x3268be, 0x8a579a, 0xbe5524, 0x48696e,
];

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Details {
    display: String,
    role: String,
    bio: String,
    color: Option<usize>,
    photo: Vec<u8>,
}

fn location(desk: &Desk, user: Id) -> Result<(WorkspacePaths, PathBuf)> {
    let paths = WorkspacePaths::from_home(std::env::home_dir().context("找不到主目录")?);
    let cursor = &desk.view.cursor;
    let file = paths.state_dir().join(format!(
        "desktop-profile-{}-{}-{user}.json",
        cursor.root, cursor.epoch
    ));
    Ok((paths, file))
}

fn picture(data: &[u8]) -> Option<Arc<Image>> {
    (!data.is_empty()).then(|| Arc::new(Image::from_bytes(ImageFormat::Png, data.to_vec())))
}

#[derive(Default)]
pub(in crate::desk) struct Profile {
    data: Details,
    raw: Option<String>,
    image: Option<Arc<Image>>,
    invalid: bool,
}

impl Profile {
    pub(in crate::desk) fn load(desk: &Desk, user: Id) -> Self {
        Self::read(desk, user).unwrap_or_else(|_| Self {
            invalid: true,
            ..Default::default()
        })
    }
    fn read(desk: &Desk, user: Id) -> Result<Self> {
        let (paths, file) = location(desk, user)?;
        if !file.try_exists()? {
            return Ok(Self::default());
        }
        let raw = paths.read_state_file(&file)?;
        let data: Details = serde_json::from_str(&raw)?;
        ensure!(
            data.photo.len() <= 256 * 1024 && data.color.is_none_or(|n| n < TONES.len()),
            "资料格式不正确"
        );
        let image = picture(&data.photo);
        Ok(Self {
            data,
            raw: Some(raw),
            image,
            invalid: false,
        })
    }
    pub(super) fn name<'a>(&'a self, original: &'a str) -> &'a str {
        if self.data.display.is_empty() {
            original
        } else {
            &self.data.display
        }
    }
    pub(super) fn summary(&self) -> String {
        [&self.data.role, &self.data.bio]
            .into_iter()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ")
    }
    pub(super) fn avatar(&self, id: Id, name: &str, size: f32) -> Div {
        badge(
            id,
            self.name(name),
            size,
            self.data.color,
            self.image.as_ref(),
        )
    }
}

fn badge(id: Id, name: &str, size: f32, color: Option<usize>, image: Option<&Arc<Image>>) -> Div {
    let index = color.unwrap_or(usize::from(id.as_bytes()[0])) % TONES.len();
    let (background, foreground) = if color.is_none() {
        (colors().event_fill, colors().accent)
    } else {
        (TONES[index], if index == 0 { 0x0b1014 } else { 0xffffff })
    };
    let base = row()
        .size(px(size))
        .flex_none()
        .rounded_full()
        .overflow_hidden()
        .justify_center()
        .bg(rgb(background));
    if let Some(photo) = image {
        base.child(img(photo.clone()).size(px(size)).rounded_full())
    } else {
        base.text_color(rgb(foreground))
            .text_size(px(size * 0.49))
            .font_weight(FontWeight::SEMIBOLD)
            .child(initial(name))
    }
}

pub(super) fn fallback(id: Id, name: &str, size: f32) -> Div {
    badge(id, name, size, None, None)
}

// Decode and resize a bounded local file off the UI thread. Re-encoding strips
// location and other camera metadata and avoids keeping the source path.
fn import(path: &std::path::Path) -> Result<Vec<u8>> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= LIMIT,
        "请选择不超过 8 MB 的 PNG 或 JPEG 文件"
    );
    let mut data = vec![];
    std::fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= LIMIT, "文件过大");
    let mut decoder = image::ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    ensure!(
        matches!(
            decoder.format(),
            Some(image::ImageFormat::Jpeg | image::ImageFormat::Png)
        ),
        "请选择 PNG 或 JPEG 图片"
    );
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(6000);
    limits.max_image_height = Some(6000);
    limits.max_alloc = Some(96 * 1024 * 1024);
    decoder.limits(limits);
    let decoded = decoder.decode().context("无法读取图片，建议使用较小尺寸")?;
    let mut encoded = Cursor::new(vec![]);
    decoded
        .resize_to_fill(144, 144, image::imageops::FilterType::Triangle)
        .to_rgba8()
        .write_to(&mut encoded, image::ImageFormat::Png)?;
    Ok(encoded.into_inner())
}

pub(super) struct Editor {
    name: Entity<InputState>,
    role: Entity<InputState>,
    bio: Entity<InputState>,
    color: Option<usize>,
    image: Option<Arc<Image>>,
}
fn field(
    text: &str,
    hint: &'static str,
    w: &mut Window,
    cx: &mut Context<Workbench>,
) -> Entity<InputState> {
    let entry = cx.new(|cx| InputState::new(w, cx).placeholder(hint));
    entry.update(cx, |s, cx| s.set_value(text.to_owned(), w, cx));
    entry
}
impl Workbench {
    pub(super) fn edit_profile(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.account.as_mut() {
            self.profile = Profile::load(&self.shown, self.shown.user_id());
            let p = &self.profile;
            if p.invalid {
                menu.error = Some("无法读取已有资料，未覆盖原文件。".into());
                cx.notify();
                return;
            }
            let name = field(&p.data.display, "留空使用账号名称", w, cx);
            name.update(cx, |s, cx| s.focus(w, cx));
            menu.error = None;
            menu.editor = Some(Editor {
                name,
                role: field(&p.data.role, "例如 产品设计", w, cx),
                bio: field(&p.data.bio, "写一句自我介绍", w, cx),
                color: p.data.color,
                image: p.image.clone(),
            });
            cx.notify();
        }
    }
    fn save_profile(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let fields = self
            .account
            .as_ref()
            .and_then(|m| m.editor.as_ref())
            .context("请重新打开资料")?;
        let value = |field: &Entity<InputState>, max: usize| -> Result<String> {
            let text = field.read(cx).value().trim().to_owned();
            ensure!(
                text.chars().count() <= max && !text.chars().any(char::is_control),
                "资料内容过长或含控制符"
            );
            Ok(text)
        };
        let data = Details {
            display: value(&fields.name, 32)?,
            role: value(&fields.role, 48)?,
            bio: value(&fields.bio, 120)?,
            color: fields.color,
            photo: fields
                .image
                .as_ref()
                .map(|i| i.bytes.clone())
                .unwrap_or_default(),
        };
        let raw = serde_json::to_string(&data)?;
        let (paths, file) = location(&self.shown, self.shown.user_id())?;
        paths
            .compare_write_state(&file, self.profile.raw.as_deref(), raw.as_bytes())
            .context("未保存，请重新打开资料并核对")?;
        self.profile = Profile {
            image: fields.image.clone(),
            data,
            raw: Some(raw),
            invalid: false,
        };
        Ok(())
    }
    fn choose_photo(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.account.as_mut().filter(|m| !m.busy) else {
            return;
        };
        menu.busy = true;
        let token = menu.token;
        let request = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择 PNG 或 JPEG 头像".into()),
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = match request.await {
                Ok(Ok(Some(files))) if files.len() == 1 => {
                    cx.background_spawn(async move { import(&files[0]).map(Some) })
                        .await
                }
                Ok(Ok(_)) => Ok(None),
                _ => Err(anyhow::anyhow!("无法打开文件选择器")),
            };
            let _ = this.update(cx, |app, cx| {
                let Some(menu) = app.account.as_mut().filter(|m| m.token == token) else {
                    return;
                };
                menu.busy = false;
                if let Some(fields) = menu.editor.as_mut() {
                    match result {
                        Ok(Some(data)) => {
                            fields.image = picture(&data);
                            menu.error = None;
                        }
                        Err(e) => menu.error = Some(e.to_string()),
                        _ => {}
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub(super) fn profile_editor(&self, fields: &Editor, cx: &mut Context<Self>) -> Div {
        let name = fields.name.read(cx).value();
        let label = if name.trim().is_empty() {
            self.shown.user_name()
        } else {
            name.trim()
        };
        let mut colors_row = row().gap_2().justify_center();
        for (n, tone) in TONES.iter().enumerate() {
            colors_row = colors_row.child(
                control(ElementId::named_usize("tone", n))
                    .rounded_full()
                    .size(px(25.))
                    .px_0()
                    .bg(rgb(*tone))
                    .children(
                        (fields.color == Some(n) && fields.image.is_none())
                            .then(|| icon(Icon::Check, 0xffffff)),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(edit) = app.account.as_mut().and_then(|m| m.editor.as_mut()) {
                            edit.color = Some(n);
                            edit.image = None;
                        }
                        cx.notify();
                    })),
            );
        }
        let mut panel = column()
            .gap_2()
            .p_2()
            .child(
                row()
                    .gap_3()
                    .child(badge(
                        self.shown.user_id(),
                        label,
                        62.,
                        fields.color,
                        fields.image.as_ref(),
                    ))
                    .child(
                        column()
                            .gap_1()
                            .child(
                                button("picture", "选择照片…")
                                    .on_click(cx.listener(|app, _, _, cx| app.choose_photo(cx))),
                            )
                            .child(caption("PNG / JPEG · 最大 8 MB")),
                    ),
            )
            .child(colors_row);
        for (text, field) in [
            ("显示名称", &fields.name),
            ("职位或角色", &fields.role),
            ("个人简介", &fields.bio),
        ] {
            panel = panel.child(caption(text)).child(
                Input::new(field)
                    .bg(gpui_kit::rgb(crate::appearance::colors().field))
                    .aria_label(text)
                    .w_full()
                    .h(px(34.)),
            );
        }
        panel
            .child(caption("仅保存在本机。选择颜色可换回文字头像。"))
            .child(
                row()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("back-profile", "取消").on_click(cx.listener(|app, _, w, cx| {
                            if let Some(m) = app.account.as_mut() {
                                m.editor = None;
                                m.error = None;
                            }
                            w.focus(&app.focus, cx);
                            cx.notify();
                        })),
                    )
                    .child(primary_button("save-profile", "保存").on_click(cx.listener(
                        |app, _, w, cx| {
                            let saved = app.save_profile(cx);
                            if let Some(menu) = app.account.as_mut() {
                                match saved {
                                    Ok(()) => {
                                        menu.editor = None;
                                        menu.error = None;
                                        w.focus(&app.focus, cx);
                                    }
                                    Err(e) => menu.error = Some(e.to_string()),
                                }
                            }
                            cx.notify();
                        },
                    ))),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imported_photo_is_square_and_invalid_content_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("photo.png");
        image::RgbImage::new(240, 150).save(&file).unwrap();
        let saved = import(&file).unwrap();
        let image = image::load_from_memory(&saved).unwrap();
        assert_eq!((image.width(), image.height()), (144, 144));
        std::fs::write(&file, b"invalid").unwrap();
        assert!(import(&file).is_err());
    }
}
