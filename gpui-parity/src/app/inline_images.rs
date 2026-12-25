//! Only visible transcript and Markdown rows request a thumbnail. One decoder
//! per window keeps rapid scrolling from queuing hundreds of decodes.
use super::*;
use anyhow::Context as _;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{cell::RefCell, collections::VecDeque, io::Read, path::Path};

const LIMIT: usize = 64 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
struct Scope {
    project: Uuid,
    session: Option<Uuid>,
    root: PathBuf,
    project_root: PathBuf,
    document: Option<PathBuf>,
    inspector: bool,
}
impl Scope {
    fn current(app: &NullwaveApp, file: bool, inspector: bool) -> Option<Self> {
        let p = app.project()?;
        let (root, document, session) = if inspector {
            let tab = p.inspector.preview.as_ref()?;
            (
                p.inspector.root.clone(),
                Some(tab.document.as_ref()?.path.clone()),
                p.selected,
            )
        } else if file {
            (
                p.root.clone(),
                Some(p.browser.document.as_ref()?.path.clone()),
                None,
            )
        } else {
            let slot = p.active()?;
            (
                slot.execution_root.as_ref().unwrap_or(&p.root).clone(),
                None,
                Some(slot.id),
            )
        };
        Some(Self {
            project: p.instance,
            project_root: p.root.clone(),
            session,
            root,
            document,
            inspector,
        })
    }
}

struct Cached {
    scope: Scope,
    url: Arc<str>,
    value: Result<chat::Attachment, String>,
    cost: usize,
    time: std::time::Instant,
}
#[derive(Default)]
pub(super) struct Thumbnails {
    entries: RefCell<VecDeque<Cached>>,
    loading: std::cell::Cell<bool>,
    retry: RefCell<Option<(Scope, Arc<str>)>>,
}

pub(super) enum Status {
    Ready(chat::Attachment),
    Loading,
    Remote,
    Failed(String),
}

// Tool outputs, unlike file previews, often refer to screenshots in /tmp
// or generated files under CODEX_HOME. Only accept explicit absolute images.
fn transcript_image_file(url: &str) -> Result<(PathBuf, std::fs::File)> {
    ensure!(
        url.len() <= 8192 && (url.starts_with('/') || url.starts_with("file://")),
        "无效的图片路径"
    );
    let decoded = percent_encoding::percent_decode_str(url).decode_utf8()?;
    ensure!(
        !decoded.split('/').any(|s| s == ".."),
        "图片路径不能包含上级目录"
    );
    let (path, _) = file_link::resolve(Path::new("/"), None, url)?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    ensure!(
        matches!(
            ext.as_str(),
            "png"
                | "apng"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "bmp"
                | "ico"
                | "tiff"
                | "tif"
                | "svg"
        ),
        "不支持的外部图片格式"
    );
    // macOS exposes these two system directories as symlinks. Use their real
    // locations so project_file can still reject symlinks in every component.
    let base = if path.starts_with("tmp") || path.starts_with("var") {
        Path::new("/private")
    } else {
        Path::new("/")
    };
    let file = files::project_file(base, &path)?;
    Ok((path, file))
}

fn image_bytes(
    root: &Path,
    doc: Option<&Path>,
    url: &str,
    remote: bool,
) -> Result<(String, Vec<u8>)> {
    if let Some(data) = url.strip_prefix("data:image/") {
        let (mime, encoded) = data.split_once(";base64,").context("无效的内嵌图片")?;
        ensure!(
            encoded.len() <= LIMIT.div_ceil(3) * 4
                && matches!(mime, "png" | "jpeg" | "gif" | "webp" | "svg" | "svg+xml"),
            "内嵌图片过大或格式不支持"
        );
        let extension = if matches!(mime, "svg" | "svg+xml") {
            "svg"
        } else {
            mime
        };
        return Ok((format!("图片.{extension}"), STANDARD.decode(encoded)?));
    }
    if url.starts_with("https://") {
        ensure!(remote, "点击以加载网络图片");
        let target = reqwest::Url::parse(url)?;
        ensure!(
            target.username().is_empty() && target.password().is_none() && target.host().is_some(),
            "无效的网络图片地址"
        );
        return tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let mut response = reqwest::Client::builder()
                    .https_only(true)
                    .redirect(reqwest::redirect::Policy::none())
                    .timeout(Duration::from_secs(12))
                    .build()?
                    .get(target)
                    .send()
                    .await?;
                ensure!(
                    response.status().is_success()
                        && response.content_length().is_none_or(|s| s <= LIMIT as u64),
                    "网络图片不可用"
                );
                let mut data = Vec::new();
                while let Some(block) = response.chunk().await? {
                    ensure!(data.len() + block.len() <= LIMIT, "图片超过 64 MiB");
                    data.extend_from_slice(&block);
                }
                let ext = image::guess_format(&data)?.extensions_str()[0];
                Ok((format!("图片.{ext}"), data))
            });
    }
    let (path, file) = match file_link::resolve(root, doc, url) {
        Ok((path, _)) => {
            let file = files::project_file(root, &path)?;
            (path, file)
        }
        Err(_) if doc.is_none() && (url.starts_with('/') || url.starts_with("file://")) => {
            transcript_image_file(url)?
        }
        Err(error) => return Err(error),
    };
    ensure!(file.metadata()?.len() <= LIMIT as u64, "图片超过 64 MiB");
    let mut data = Vec::new();
    file.take((LIMIT + 1) as u64).read_to_end(&mut data)?;
    ensure!(data.len() <= LIMIT, "图片超过 64 MiB");
    Ok((
        path.file_name().unwrap().to_string_lossy().into_owned(),
        data,
    ))
}

impl NullwaveApp {
    pub(super) fn thumbnail(
        &self,
        url: Arc<str>,
        file: bool,
        inspector: bool,
        retry: bool,
        cx: &Context<Self>,
    ) -> Status {
        let Some(scope) = Scope::current(self, file, inspector) else {
            return Status::Failed("会话或文件已关闭".into());
        };
        let cache = &self.thumbnails;
        let matches_url =
            |other: &Arc<str>| Arc::ptr_eq(&url, other) || (url.len() <= 8192 && &url == other);
        let retry = retry
            || cache
                .retry
                .borrow()
                .as_ref()
                .is_some_and(|(s, u)| *s == scope && matches_url(u));
        if retry && cache.loading.get() {
            cache.retry.replace(Some((scope, url)));
            return Status::Loading;
        }
        if retry {
            cache.retry.take();
        }
        let mut items = cache.entries.borrow_mut();
        if let Some(pos) = items
            .iter()
            .position(|e| e.scope == scope && matches_url(&e.url))
        {
            let entry = items.remove(pos).unwrap();
            if !retry
                && (url.starts_with("data:")
                    || url.starts_with("https://")
                    || entry.time.elapsed() < Duration::from_secs(60))
            {
                let status = entry
                    .value
                    .clone()
                    .map_or_else(Status::Failed, Status::Ready);
                items.push_back(entry);
                return status;
            }
        }
        if !retry && url.starts_with("https://") {
            return Status::Remote;
        }
        if cache.loading.replace(true) {
            return Status::Loading;
        }
        let src = url.clone();
        let root = scope.root.clone();
        let project = scope.project_root.clone();
        let doc = scope.document.clone();
        let job = cx.background_spawn(async move {
            image_bytes(&root, doc.as_deref(), &src, retry)
                .or_else(|error| {
                    if doc.is_none()
                        && root != project
                        && !src.starts_with(['/', ':'])
                        && !src.starts_with("data:")
                        && !src.contains("://")
                        && error.downcast_ref::<rustix::io::Errno>()
                            == Some(&rustix::io::Errno::NOENT)
                    {
                        image_bytes(&project, None, &src, false)
                    } else {
                        Err(error)
                    }
                })
                .and_then(|(name, data)| composer::images::decode_preview(name, data))
                .map_err(|e| {
                    if e.downcast_ref::<rustix::io::Errno>() == Some(&rustix::io::Errno::NOENT) {
                        "找不到图片文件".into()
                    } else {
                        e.to_string().chars().take(48).collect()
                    }
                })
        });
        cx.spawn(async move |app, cx| {
            let value = job.await;
            let _ = app.update(cx, |app, cx| {
                app.thumbnails.loading.set(false);
                if Scope::current(app, file, inspector).as_ref() == Some(&scope) {
                    let cost = url.len()
                        + value.as_ref().map_or(0, |v| {
                            v.bytes.len()
                                + v.preview.bytes.len()
                                + 4 * v.dimensions.0 as usize * v.dimensions.1 as usize
                        });
                    let items = app.thumbnails.entries.get_mut();
                    let mut size = items.iter().map(|e| e.cost).sum::<usize>();
                    while items.len() >= 80 || size + cost > LIMIT {
                        let Some(old) = items.pop_front() else { break };
                        size -= old.cost;
                    }
                    items.push_back(Cached {
                        scope,
                        url,
                        value,
                        cost,
                        time: std::time::Instant::now(),
                    });
                }
                cx.notify();
            });
        })
        .detach();
        Status::Loading
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transcript_images_can_come_from_temporary_files_but_cannot_follow_links() -> Result<()> {
        let project = tempfile::tempdir()?;
        let captures = tempfile::tempdir_in("/tmp")?;
        let path = captures.path().join("查看 截图.png");
        image::DynamicImage::new_rgba8(8, 12).save(&path)?;
        let uri = reqwest::Url::from_file_path(&path).unwrap();
        for source in [path.to_str().unwrap(), uri.as_str()] {
            let (name, original) = image_bytes(project.path(), None, source, false)?;
            let image = composer::images::decode_preview(name, original)?;
            assert_eq!(image.dimensions, (8, 12));
            assert!(
                image_bytes(project.path(), Some(Path::new("README.md")), source, true).is_err()
            );
        }
        let link = captures.path().join("link.png");
        std::os::unix::fs::symlink(&path, &link)?;
        for source in [
            link.to_str().unwrap(),
            "/tmp/../private/tmp/escape.png",
            "file://host/tmp/screen.png",
            "/etc/hosts",
        ] {
            assert!(image_bytes(project.path(), None, source, true).is_err());
        }
        Ok(())
    }

    #[test]
    fn local_and_embedded_images_are_resolved_without_escaping_the_root() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        std::fs::create_dir(root.join("docs"))?;
        let mut buffer = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(800, 400).write_to(&mut buffer, image::ImageFormat::Png)?;
        let bytes = buffer.into_inner();
        std::fs::write(root.join("示例 1.png"), &bytes)?;
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#5ce1e6"/></svg>"##;
        std::fs::write(root.join("docs/diagram.svg"), svg)?;
        std::os::unix::fs::symlink(root.join("示例 1.png"), root.join("alias"))?;
        let data = format!("data:image/png;base64,{}", STANDARD.encode(&bytes));
        for source in ["../示例%201.png", data.as_str()] {
            let (name, original) =
                image_bytes(root, Some(Path::new("docs/readme.md")), source, false)?;
            let item = composer::images::decode_preview(name, original)?;
            assert_eq!(&*item.bytes, &bytes);
            assert_eq!(item.dimensions, (640, 320));
            assert_eq!(
                files::decode_image(&item.bytes, false)?.size(0).width.0,
                800
            );
        }
        let (name, svg) = image_bytes(
            root,
            Some(Path::new("docs/readme.md")),
            "diagram.svg",
            false,
        )?;
        assert_eq!(name, "diagram.svg");
        assert_eq!(
            composer::images::decode_preview(name, svg)?.dimensions,
            (40, 20)
        );
        let embedded_svg = format!(
            "data:image/svg+xml;base64,{}",
            STANDARD.encode(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#5ce1e6"/></svg>"##.as_bytes()
            )
        );
        let (name, svg) = image_bytes(
            root,
            Some(Path::new("docs/readme.md")),
            &embedded_svg,
            false,
        )?;
        let item = composer::images::decode_preview(name, svg)?;
        assert_eq!(item.mime, "image/svg+xml");
        assert_eq!(item.dimensions, (40, 20));
        for url in [
            "alias",
            "../x",
            "file:///etc/hosts",
            "https://example.org/a.png",
            "http://example.org/a.png",
            "data:image/png;base64,?",
        ] {
            assert!(image_bytes(root, None, url, false).is_err());
        }
        Ok(())
    }
}
