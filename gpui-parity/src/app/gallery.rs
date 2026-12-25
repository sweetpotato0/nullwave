//! One full-size decode at a time, even when the user rapidly changes images.
use super::*;
use chat::Attachment;
use std::{io::Write, path::Path};

pub(super) struct Gallery {
    owner: (Uuid, Option<Uuid>, Option<PathBuf>),
    panel: Option<Panel>,
    revision: Revision,
    pub images: Arc<[Attachment]>,
    pub selected: usize,
    pub artwork: Option<Result<Arc<gpui::RenderImage>, String>>,
}

impl Gallery {
    fn decode(item: &Attachment) -> Result<Arc<gpui::RenderImage>> {
        files::decode_image(&item.bytes, item.mime == "image/svg+xml")
    }

    pub fn visible(&self, app: &NullwaveApp) -> bool {
        app.gallery_owner() == Some(self.owner.clone()) && app.panel == self.panel
    }

    fn step(&mut self, delta: isize) -> bool {
        let Some(next) = self
            .selected
            .checked_add_signed(delta)
            .filter(|&n| n < self.images.len())
        else {
            return false;
        };
        self.revision.cancel();
        self.selected = next;
        self.artwork = None;
        true
    }
}

fn save_copy(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("无效的保存路径"))?;
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        ensure!(meta.is_file(), "只能替换普通文件");
    }
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

impl NullwaveApp {
    fn gallery_owner(&self) -> Option<(Uuid, Option<Uuid>, Option<PathBuf>)> {
        let p = self.project()?;
        if p.files {
            Some((
                p.instance,
                None,
                Some(p.browser.document.as_ref()?.path.clone()),
            ))
        } else {
            Some((p.instance, Some(p.active()?.id), None))
        }
    }

    pub(super) fn show_gallery(
        &mut self,
        images: Arc<[Attachment]>,
        selected: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(owner) = self.gallery_owner() else {
            return;
        };
        if selected >= images.len() {
            return;
        }
        self.gallery = Some(Gallery {
            owner,
            panel: self.panel,
            images,
            selected,
            revision: Revision::default(),
            artwork: None,
        });
        self.load_gallery(cx);
        cx.notify();
    }

    pub(super) fn step_gallery(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.gallery.as_mut().is_some_and(|g| g.step(delta)) {
            self.load_gallery(cx);
            cx.notify();
        }
    }

    fn load_gallery(&mut self, cx: &mut Context<Self>) {
        if self.decoding_image {
            return;
        }
        let Some(g) = self.gallery.as_mut() else {
            return;
        };
        self.decoding_image = true;
        let token = g.revision.next();
        let check = token.clone();
        let item = g.images[g.selected].clone();
        let worker = cx.background_spawn(async move {
            if check.load(Ordering::Acquire) {
                return None;
            }
            Some(Gallery::decode(&item).map_err(|e| e.to_string()))
        });
        cx.spawn(async move |app, cx| {
            let result = worker.await;
            let _ = app.update(cx, |app, cx| {
                app.decoding_image = false;
                if !app.gallery.as_ref().is_some_and(|g| g.visible(app)) {
                    app.gallery = None;
                } else if let Some(g) = app.gallery.as_mut() {
                    if g.revision.accepts(&token) {
                        g.artwork = result;
                    } else {
                        // The previous frame has been discarded. Only decode the latest selection.
                        app.load_gallery(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn copy_selected_image(&self, cx: &mut Context<Self>) {
        if let Some(g) = &self.gallery {
            copy_original(&g.images[g.selected], cx);
        }
    }

    pub(super) fn image_options(
        &self,
        images: Arc<[Attachment]>,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let owner = self.gallery_owner();
        self.popup_options(
            window,
            cx,
            usize::MAX,
            vec![
                "预览图片".into(),
                "添加到会话".into(),
                "复制图片".into(),
                "存储副本…".into(),
            ],
            move |app, choice, cx| {
                if owner.is_none() || app.gallery_owner() != owner {
                    return;
                }
                let Some(image) = images.get(index) else {
                    return;
                };
                match choice {
                    0 => app.show_gallery(images, index, cx),
                    1 => {
                        if let Some(chat) = app.chat_mut().filter(|c| c.writable()) {
                            if chat.preparing
                                || chat.images.len() >= 8
                                || chat.images.iter().map(|i| i.bytes.len()).sum::<usize>()
                                    + image.bytes.len()
                                    > chat::IMAGE_BYTES
                            {
                                app.notice =
                                    "请等待图片准备完成，每条消息最多 8 张图片，共 8 MiB".into();
                                return;
                            }
                            chat.images.push(image.clone());
                            app.focus(Field::Composer);
                        }
                    }
                    2 => copy_original(image, cx),
                    3 => {
                        let root = app.project().unwrap().root.clone();
                        let owner = owner.clone();
                        let dialog = cx.prompt_for_new_path(&root, Some(&image.name));
                        let data = image.bytes.clone();
                        cx.spawn(async move |app, cx| {
                            let Ok(Ok(Some(path))) = dialog.await else {
                                return;
                            };
                            let saved = cx
                                .background_spawn(async move { save_copy(&path, &data) })
                                .await;
                            let _ = app.update(cx, |app, cx| {
                                if app.gallery_owner() == owner {
                                    app.notice = match saved {
                                        Ok(()) => "图片副本已保存".into(),
                                        Err(e) => format!("保存图片失败，{e}"),
                                    };
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    }
                    _ => {}
                }
            },
        );
    }
}

fn copy_original(image: &Attachment, cx: &mut Context<NullwaveApp>) {
    if let Some(format) = gpui::ImageFormat::from_mime_type(image.mime) {
        cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image::from_bytes(
            format,
            image.bytes.to_vec(),
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saving_a_copy_keeps_original_bytes_and_refuses_links() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("图片.png");
        save_copy(&path, b"before")?;
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&path, &link)?;
        assert!(save_copy(&link, b"bad").is_err());
        assert_eq!(std::fs::read(&path)?, b"before");
        save_copy(&path, b"after")?;
        assert_eq!(std::fs::read(&path)?, b"after");
        Ok(())
    }
    #[test]
    fn original_image_preview_uses_the_attachments_format() -> Result<()> {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="42" height="42"/>"#;
        let item = composer::images::decode_preview("test.svg".into(), svg.to_vec())?;
        let original = Gallery::decode(&item)?;
        assert_eq!(u32::from(original.size(0).width), 1024);
        Ok(())
    }

    #[test]
    fn navigation_cancels_only_superseded_frames() {
        let image = Attachment {
            name: "image.png".into(),
            mime: "image/png",
            dimensions: (1, 1),
            bytes: Arc::from([]),
            preview: Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, vec![])),
        };
        let mut g = Gallery {
            owner: (Uuid::nil(), Some(Uuid::nil()), None),
            panel: None,
            revision: Default::default(),
            images: vec![image; 2].into(),
            selected: 0,
            artwork: None,
        };
        let first = g.revision.next();
        assert!(!g.step(-1) && g.revision.accepts(&first));
        assert!(g.step(1) && first.load(Ordering::Acquire));
        let last = g.revision.next();
        assert!(!g.step(1) && g.revision.accepts(&last));
        drop(g);
        assert!(last.load(Ordering::Acquire));
    }
}
