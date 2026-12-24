use super::*;
use crate::app::chat::{Attachment, IMAGE_BYTES};
use anyhow::Context as _;
use std::{io::Read, os::unix::fs::OpenOptionsExt, path::PathBuf};
pub(in crate::app) fn decode(name: String, bytes: Vec<u8>) -> Result<Attachment> {
    ensure!(bytes.len() <= IMAGE_BYTES, "图片超过 8 MiB");
    decode_preview(name, bytes)
}

pub(in crate::app) fn decode_preview(name: String, bytes: Vec<u8>) -> Result<Attachment> {
    ensure!(bytes.len() <= 64 * 1024 * 1024, "图片超过 64 MiB");
    let (mime, resized) = match image::guess_format(&bytes) {
        Ok(format) => {
            ensure!(
                matches!(
                    format,
                    image::ImageFormat::Png
                        | image::ImageFormat::Jpeg
                        | image::ImageFormat::Gif
                        | image::ImageFormat::WebP
                        | image::ImageFormat::Bmp
                        | image::ImageFormat::Ico
                        | image::ImageFormat::Tiff
                ),
                "不支持此图片格式"
            );
            (
                format.to_mime_type(),
                files::raster(&bytes, 640)?.into_rgba8(),
            )
        }
        Err(_) => ("image/svg+xml", svg_preview(&bytes)?),
    };
    let dimensions = resized.dimensions();
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(resized)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    Ok(Attachment {
        name: name.chars().filter(|c| !c.is_control()).take(120).collect(),
        dimensions,
        preview: Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png)),
        mime,
        bytes: bytes.into(),
    })
}

fn svg_preview(bytes: &[u8]) -> Result<image::RgbaImage> {
    ensure!(bytes.len() <= files::LIMIT, "SVG 超过预览上限");
    let mut options = resvg::usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
    let tree = resvg::usvg::Tree::from_data(bytes, &options)?;
    let size = tree.size();
    let longest = size.width().max(size.height());
    ensure!(longest.is_finite() && longest > 0., "SVG 尺寸无效");
    let scale = (640. / longest).min(1.);
    let target = (
        (size.width() * scale).round().max(1.) as u32,
        (size.height() * scale).round().max(1.) as u32,
    );
    let rendered = files::decode_image(bytes, true)?;
    let size = rendered.size(0);
    let width = u32::from(size.width);
    let height = u32::from(size.height);
    let mut pixels = image::RgbaImage::from_raw(
        width,
        height,
        rendered.as_bytes(0).context("SVG 预览为空")?.to_vec(),
    )
    .context("无法读取 SVG 预览")?;
    // GPUI render frames are BGRA while the image crate encodes RGBA.
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let image = image::DynamicImage::ImageRgba8(pixels);
    Ok(if (width, height) == target {
        image.into_rgba8()
    } else {
        image
            .resize_exact(target.0, target.1, image::imageops::FilterType::Lanczos3)
            .into_rgba8()
    })
}
fn load(path: PathBuf) -> Result<Attachment> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(&path)?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "只能添加普通图片文件");
    ensure!(metadata.len() <= IMAGE_BYTES as u64, "图片超过 8 MiB");
    let mut bytes = Vec::new();
    file.take((IMAGE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    decode(
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        bytes,
    )
}
impl NullwaveApp {
    pub(in crate::app) fn choose_images(&mut self, cx: &mut Context<Self>) {
        let owner = self.active_owner();
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("添加对话图片".into()),
        });
        cx.spawn(async move |app, cx| {
            if let Ok(Ok(Some(paths))) = request.await {
                let _ = app.update(cx, |app, cx| {
                    if owner.is_some() && app.active_owner() == owner {
                        app.add_images(paths.into_iter().take(8).collect(), cx)
                    }
                });
            }
        })
        .detach();
    }
    pub(in crate::app) fn add_images(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let Some(index) = self.current else { return };
        let Some(id) = self.projects[index].selected else {
            return;
        };
        let expected = self.projects[index].root.clone();
        let Some(chat) = self.projects[index].chat_mut() else {
            return;
        };
        if chat.preparing || chat.images.len() >= 8 {
            self.notice = "每条消息最多附加 8 张图片".into();
            cx.notify();
            return;
        }
        let count = (8 - chat.images.len()).min(paths.len());
        chat.preparing = true;
        let ticket = chat.revision_token();
        let worker = cx.background_executor().spawn(async move {
            let mut items = Vec::new();
            let mut total = 0usize;
            for path in paths.into_iter().take(count) {
                if !path.starts_with(std::env::temp_dir())
                    && std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink())
                {
                    anyhow::bail!("不能通过符号链接读取图片")
                }
                let image = load(path)?;
                total = total.saturating_add(image.bytes.len());
                ensure!(total <= IMAGE_BYTES, "一条消息中的图片总量不能超过 8 MiB");
                items.push(image);
            }
            anyhow::Ok(items)
        });
        cx.spawn(async move |app, cx| {
            let result = worker.await;
            let _ = app.update(cx, |app, cx| {
                if app.projects.get(index).is_none_or(|p| p.root != expected) {
                    return;
                }
                let Some(chat) = app.projects[index]
                    .slot_mut(id)
                    .and_then(|s| match &mut s.kind {
                        Kind::Chat(c) => Some(c),
                        _ => None,
                    })
                else {
                    return;
                };
                chat.preparing = false;
                if !ticket.load(Ordering::Acquire) {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(items)
                        if chat.images.len() + items.len() <= 8
                            && chat
                                .images
                                .iter()
                                .map(|item| item.bytes.len())
                                .sum::<usize>()
                                .saturating_add(
                                    items.iter().map(|item| item.bytes.len()).sum::<usize>(),
                                )
                                <= IMAGE_BYTES =>
                    {
                        chat.images.extend(items)
                    }
                    Ok(_) => app.notice = "每条消息最多 8 张图片，共 8 MiB".into(),
                    Err(error) => app.notice = error.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(in crate::app) fn capture_image(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.current else { return };
        let Some(id) = self.projects[index].selected else {
            return;
        };
        let Some(chat) = self.projects[index].chat_mut() else {
            return;
        };
        if chat.preparing || chat.images.len() >= 8 {
            self.notice = "每条消息最多附加 8 张图片".into();
            cx.notify();
            return;
        }
        chat.preparing = true;
        let token = chat.revision_token();
        let worker = cx.background_executor().spawn(async move {
            let directory = tempfile::Builder::new()
                .prefix("nullwave-screenshot-")
                .tempdir()?;
            let path = directory.path().join("capture.png");
            let status = std::process::Command::new("/usr/sbin/screencapture")
                .args(["-i", "-x", "-t", "png"])
                .arg(&path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()?;
            if !path.try_exists()? && (status.success() || status.code() == Some(1)) {
                return Ok(None);
            }
            ensure!(status.success(), "屏幕截图失败（{status}）");
            load(path).map(Some)
        });
        cx.spawn(async move |app, cx| {
            let result = worker.await;
            let _ = app.update(cx, |app, cx| {
                let Some(chat) = app
                    .projects
                    .get_mut(index)
                    .and_then(|project| project.slot_mut(id))
                    .and_then(|slot| match &mut slot.kind {
                        Kind::Chat(chat) => Some(chat),
                        _ => None,
                    })
                else {
                    return;
                };
                chat.preparing = false;
                if token.load(Ordering::Acquire) {
                    match result {
                        Ok(Some(image))
                            if chat.images.len() < 8
                                && chat
                                    .images
                                    .iter()
                                    .map(|item| item.bytes.len())
                                    .sum::<usize>()
                                    .saturating_add(image.bytes.len())
                                    <= IMAGE_BYTES =>
                        {
                            chat.images.push(image)
                        }
                        Ok(Some(_)) => app.notice = "每条消息最多 8 张图片，共 8 MiB".into(),
                        Ok(None) => {}
                        Err(error) => app.notice = error.to_string(),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(in crate::app) fn remove_image(&mut self, index: usize) {
        if let Some(chat) = self.chat_mut()
            && index < chat.images.len()
        {
            chat.images.remove(index);
        }
    }
    pub(in crate::app) fn paste_image(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(image) = cx.read_from_clipboard().and_then(|item| {
            item.entries().iter().find_map(|entry| match entry {
                gpui::ClipboardEntry::Image(image) => Some(image.clone()),
                _ => None,
            })
        }) else {
            return false;
        };
        if image.bytes.len() > IMAGE_BYTES
            || !matches!(
                image.format,
                gpui::ImageFormat::Png
                    | gpui::ImageFormat::Jpeg
                    | gpui::ImageFormat::Gif
                    | gpui::ImageFormat::Webp
            )
        {
            return false;
        }
        let Some(index) = self.current else {
            return false;
        };
        let Some(id) = self.projects[index].selected else {
            return false;
        };
        let Some(chat) = self.projects[index].chat_mut() else {
            return false;
        };
        if chat.preparing || chat.images.len() >= 8 {
            return false;
        }
        chat.preparing = true;
        let token = chat.revision_token();
        let name = format!("剪贴板图片.{}", image.format.extension());
        let bytes = image.bytes;
        let worker = cx
            .background_executor()
            .spawn(async move { decode(name, bytes) });
        cx.spawn(async move |app, cx| {
            let result = worker.await;
            let _ = app.update(cx, |app, cx| {
                let Some(chat) = app
                    .projects
                    .get_mut(index)
                    .and_then(|project| project.slot_mut(id))
                    .and_then(|slot| match &mut slot.kind {
                        Kind::Chat(chat) => Some(chat),
                        _ => None,
                    })
                else {
                    return;
                };
                chat.preparing = false;
                if token.load(Ordering::Acquire) {
                    match result {
                        Ok(image)
                            if chat.images.len() < 8
                                && chat
                                    .images
                                    .iter()
                                    .map(|item| item.bytes.len())
                                    .sum::<usize>()
                                    .saturating_add(image.bytes.len())
                                    <= IMAGE_BYTES =>
                        {
                            chat.images.push(image)
                        }
                        Ok(_) => app.notice = "每条消息最多 8 张图片，共 8 MiB".into(),
                        Err(error) => app.notice = error.to_string(),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_oversized_and_unknown_images() {
        assert!(decode("bad".into(), vec![0; IMAGE_BYTES + 1]).is_err());
        assert!(decode("bad".into(), b"not an image".to_vec()).is_err());
    }
    #[test]
    fn previews_are_bounded_without_changing_transport_bytes() {
        use image::ImageEncoder;
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(
                &[0x7f; 1024 * 4 * 4],
                1024,
                4,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        let image = decode("one.png".into(), bytes.clone()).unwrap();
        assert_eq!(&*image.bytes, &bytes);
        assert_eq!(image.preview.format, gpui::ImageFormat::Png);
        let preview = image::load_from_memory(&image.preview.bytes).unwrap();
        assert_eq!((preview.width(), preview.height()), (640, 3));
        let full = files::decode_image(&image.bytes, false).unwrap();
        assert_eq!(full.size(0).width.0, 1024);
        assert_eq!(full.size(0).height.0, 4);
    }

    #[test]
    fn svg_image_previews_keep_a_raster_thumbnail_and_original_source() -> Result<()> {
        let bytes = br##"<svg xmlns="http://www.w3.org/2000/svg" width="900" height="450"><rect width="900" height="450" fill="#5ce1e6"/></svg>"##.to_vec();
        let image = decode_preview("diagram.svg".into(), bytes.clone())?;
        assert_eq!(image.mime, "image/svg+xml");
        assert_eq!(image.dimensions, (640, 320));
        assert_eq!(&*image.bytes, bytes.as_slice());
        Ok(())
    }
}
