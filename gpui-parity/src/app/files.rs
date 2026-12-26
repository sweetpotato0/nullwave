//! Directory-descriptor based access, including the final save check and rename.
use anyhow::{Context, Result, ensure};
use rustix::fs::{self, AtFlags, Dir, FileType, Mode, OFlags};
use std::{
    cmp::Ordering,
    fs::File,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
    sync::Arc,
};
use workbench_core::{git, search};

pub(super) const LIMIT: usize = workbench_core::formatter::MAX_TEXT_BYTES;
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
use super::{markdown::Reading, syntax};
use std::collections::{HashMap, HashSet};
const MAX_ROWS: usize = 16_384;
const SAFE: OFlags = OFlags::NOFOLLOW
    .union(OFlags::CLOEXEC)
    .union(OFlags::NONBLOCK);

pub(super) fn validate(path: &Path) -> Result<()> {
    let raw = path.as_os_str().as_bytes();
    ensure!(
        raw.len() <= 8192
            && !raw.contains(&0)
            && raw
                .split(|b| *b == b'/')
                .all(|s| !matches!(s, b"" | b"." | b"..")),
        "请选择项目内的相对路径"
    );
    Ok(())
}
fn directory(root: &Path, path: &Path) -> Result<OwnedFd> {
    let flags = SAFE | OFlags::DIRECTORY | OFlags::RDONLY;
    let mut fd = fs::open(root, flags, Mode::empty())?;
    if !path.as_os_str().is_empty() {
        validate(path)?;
        for part in path {
            fd = fs::openat(&fd, part, flags, Mode::empty())?;
        }
    }
    Ok(fd)
}
pub(super) fn project_file(root: &Path, path: &Path) -> Result<File> {
    validate(path)?;
    let parent = directory(root, path.parent().unwrap())?;
    let file = File::from(fs::openat(
        parent,
        path.file_name().unwrap(),
        SAFE | OFlags::RDONLY,
        Mode::empty(),
    )?);
    ensure!(file.metadata()?.is_file(), "请选择普通文件");
    Ok(file)
}

/// Only used for absolute source paths returned by a local language server.
/// Walk from / with O_NOFOLLOW on every component, including on later reopens.
pub(super) fn library_file(path: &Path) -> Result<File> {
    ensure!(
        super::lsp::Language::for_path(path).is_some(),
        "仅支持查看 Rust、Go 和 Python 库源码"
    );
    let relative = path.strip_prefix("/").context("库定义路径无效")?;
    project_file(Path::new("/"), relative)
}

pub(super) fn library_preview(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<Document> {
    ensure!(!cancelled(), "已取消");
    let text = read(&library_file(path)?)?;
    ensure!(!cancelled(), "已取消");
    Ok(Document::parse(path.to_owned(), false, text, cancelled))
}

fn read(file: &File) -> Result<String> {
    let meta = file.metadata()?;
    ensure!(meta.is_file(), "请选择普通文件");
    ensure!(meta.len() <= LIMIT as u64, "文件超过 1 MiB 预览上限");
    let mut data = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() <= LIMIT && !data.contains(&0),
        "文件过大或包含二进制内容"
    );
    String::from_utf8(data).context("仅支持 UTF-8 文本")
}
#[cfg(test)]
fn preview(root: &Path, path: &Path, diff: bool) -> Result<Document> {
    preview_cancellable(root, path, diff, &|| false)
}

pub fn preview_cancellable(
    root: &Path,
    path: &Path,
    diff: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Document> {
    ensure!(!cancelled(), "已取消");
    validate(path)?;
    let text = if diff {
        String::from_utf8_lossy(&git::diff(root, path).map_err(|e| anyhow::anyhow!("{e}"))?)
            .into_owned()
    } else {
        let file = project_file(root, path)?;
        let extension = extension(path);
        if matches!(
            extension.as_str(),
            "png"
                | "apng"
                | "jpeg"
                | "jpg"
                | "webp"
                | "gif"
                | "svg"
                | "bmp"
                | "ico"
                | "tiff"
                | "tif"
        ) {
            let meta = file.metadata()?;
            ensure!(
                meta.is_file() && meta.len() <= MAX_IMAGE_BYTES,
                "请选择 64 MiB 以内的普通图片文件"
            );
            let mut bytes = Vec::new();
            file.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() as u64 <= MAX_IMAGE_BYTES,
                "图片超过 64 MiB 预览上限"
            );
            let svg = extension == "svg";
            let image = decode_image(&bytes, svg);
            let source = (svg && bytes.len() <= LIMIT && !bytes.contains(&0))
                .then(|| String::from_utf8(bytes).ok())
                .flatten();
            if image.is_err() && source.is_none() {
                return Err(image.err().unwrap());
            }
            let mut doc = Document::new(path.to_owned(), false, source.unwrap_or_default());
            doc.image = image.ok();
            return Ok(doc);
        }
        read(&file)?
    };
    ensure!(!cancelled(), "已取消");
    Ok(Document::parse(path.to_owned(), diff, text, cancelled))
}
pub fn save(root: &Path, path: &Path, original: &str, edited: &str) -> Result<()> {
    validate(path)?;
    ensure!(
        edited.len() <= LIMIT && !edited.contains('\0'),
        "编辑内容超过 1 MiB 或含有二进制数据"
    );
    let parent = directory(root, path.parent().unwrap())?;
    let name = path.file_name().unwrap();
    let source = File::from(fs::openat(
        &parent,
        name,
        SAFE | OFlags::RDWR,
        Mode::empty(),
    )?);
    let before = fs::fstat(&source)?;
    ensure!(
        read(&source)? == original,
        "文件已被其他程序修改，请复制编辑内容并重新载入"
    );
    let tmp = format!(".nullwave-{}", uuid::Uuid::new_v4());
    let mut out = File::from(fs::openat(
        &parent,
        &tmp,
        SAFE | OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL,
        Mode::RUSR | Mode::WUSR,
    )?);
    let result = (|| -> Result<()> {
        // SAFETY: Both descriptors stay open here. A null copyfile state asks macOS to manage the temporary state.
        if unsafe {
            libc::fcopyfile(
                source.as_raw_fd(),
                out.as_raw_fd(),
                std::ptr::null_mut(),
                libc::COPYFILE_METADATA,
            )
        } != 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        out.write_all(edited.as_bytes())?;
        out.sync_all()?;
        let after = fs::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
        ensure!(
            before.st_dev == after.st_dev
                && before.st_ino == after.st_ino
                && before.st_size == after.st_size
                && before.st_mtime == after.st_mtime
                && before.st_mtime_nsec == after.st_mtime_nsec,
            "文件已移动或修改，请重新载入"
        );
        fs::renameat(&parent, &tmp, &parent, name)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::unlinkat(&parent, &tmp, AtFlags::empty());
    }
    result
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Compare directory entries with the natural numeric ordering used by
/// native file browsers. Keep raw Unix names so sorting remains deterministic
/// for paths that are not valid UTF-8.
fn natural_name_cmp(left: &[u8], right: &[u8]) -> Ordering {
    let (mut li, mut ri) = (0, 0);
    while li < left.len() && ri < right.len() {
        if left[li].is_ascii_digit() && right[ri].is_ascii_digit() {
            let (mut le, mut re) = (li, ri);
            while le < left.len() && left[le].is_ascii_digit() {
                le += 1;
            }
            while re < right.len() && right[re].is_ascii_digit() {
                re += 1;
            }
            let (mut ls, mut rs) = (li, ri);
            while ls < le && left[ls] == b'0' {
                ls += 1;
            }
            while rs < re && right[rs] == b'0' {
                rs += 1;
            }
            let order = (le - ls)
                .cmp(&(re - rs))
                .then_with(|| left[ls..le].cmp(&right[rs..re]))
                .then_with(|| (le - li).cmp(&(re - ri)));
            if order != Ordering::Equal {
                return order;
            }
            li = le;
            ri = re;
        } else {
            let order = left[li]
                .to_ascii_lowercase()
                .cmp(&right[ri].to_ascii_lowercase());
            if order != Ordering::Equal {
                return order;
            }
            li += 1;
            ri += 1;
        }
    }
    left.len().cmp(&right.len())
}

pub(super) fn raster(bytes: &[u8], max_dimension: u32) -> Result<image::DynamicImage> {
    use image::ImageDecoder;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().context("无法解码图片")?;
    let (w, h) = decoder.dimensions();
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 40_000_000,
        "图片尺寸超过 40 MP 或无效"
    );
    ensure!(
        decoder.total_bytes() <= 160 * 1024 * 1024,
        "图片解码尺寸超过上限"
    );
    let orientation = decoder.orientation().ok();
    let mut decoded = image::DynamicImage::from_decoder(decoder)?;
    if let Some(o) = orientation {
        decoded.apply_orientation(o);
    }
    if decoded.width().max(decoded.height()) > max_dimension {
        decoded = decoded.thumbnail(max_dimension, max_dimension);
    }
    Ok(decoded)
}

pub(super) fn decode_image(bytes: &[u8], svg: bool) -> Result<Arc<gpui::RenderImage>> {
    let mut pixels = if svg {
        // External resources must never escape the descriptor-checked project.
        ensure!(
            bytes.len() <= LIMIT && !bytes.starts_with(&[0x1f, 0x8b]),
            "SVG 超过预览上限"
        );
        let mut options = resvg::usvg::Options::default();
        options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
        let tree = resvg::usvg::Tree::from_data(bytes, &options)?;
        let size = tree.size();
        let longest = size.width().max(size.height());
        let scale = longest.clamp(1024., 3072.) / longest;
        ensure!(scale.is_finite(), "SVG 尺寸无效");
        let (w, h) = (
            (size.width() * scale).round().max(1.) as u32,
            (size.height() * scale).round().max(1.) as u32,
        );
        let mut map = resvg::tiny_skia::Pixmap::new(w, h).context("无法分配 SVG 预览")?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(scale, scale),
            &mut map.as_mut(),
        );
        let mut data = map.take();
        for pixel in data.chunks_exact_mut(4) {
            let alpha = u32::from(pixel[3]);
            if alpha > 0 && alpha < 255 {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
        image::RgbaImage::from_raw(w, h, data).context("无法解码 SVG")?
    } else {
        raster(bytes, 3072)?.into_rgba8()
    };
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(gpui::RenderImage::new([image::Frame::new(
        pixels,
    )])))
}

pub struct Document {
    pub image: Option<Arc<gpui::RenderImage>>,
    pub reading: Option<Arc<Reading>>,
    pub path: PathBuf,
    pub diff: bool,
    pub diff_label: Option<String>,
    pub text: Arc<str>,
    pub starts: Vec<usize>,
    pub widest: usize,
    pub syntax: Vec<syntax::Span>,
}
impl Document {
    pub fn is_library(&self) -> bool {
        self.path.is_absolute()
    }

    pub fn from_saved(path: PathBuf, text: String) -> Self {
        let mut document = Self::new(path, false, text);
        if extension(&document.path) == "svg" {
            document.image = decode_image(document.text.as_bytes(), true).ok();
        }
        document
    }
    pub fn new(path: PathBuf, diff: bool, text: String) -> Self {
        Self::parse(path, diff, text, &|| false)
    }
    fn parse(path: PathBuf, diff: bool, text: String, cancelled: &dyn Fn() -> bool) -> Self {
        let starts: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        let reading = if !diff && matches!(extension(&path).as_str(), "md" | "markdown" | "mdown") {
            Reading::parse_file(&text, cancelled).map(Arc::new)
        } else {
            None
        };
        let diff_label = (diff && !text.is_empty()).then(|| {
            let counts = git::diff_counts(text.as_bytes());
            format!(
                "{}Diff · +{} −{} · {} hunk{}",
                if counts.partial { "可见 " } else { "" },
                counts.added,
                counts.removed,
                counts.hunks,
                if counts.hunks == 1 { "" } else { "s" }
            )
        });
        let syntax = if diff {
            syntax::diff_source(&path, &text, 0, cancelled)
        } else {
            syntax::source(&path, &text, cancelled)
        };
        Self {
            image: None,
            syntax,
            diff_label,
            reading,
            path,
            diff,
            widest: if diff {
                starts
                    .iter()
                    .enumerate()
                    .max_by_key(|(i, start)| {
                        starts.get(*i + 1).copied().unwrap_or(text.len()) - **start
                    })
                    .map_or(0, |(i, _)| i)
            } else {
                0
            },
            text: text.into(),
            starts,
        }
    }
    pub fn reading_state(&self) -> Option<gpui::ListState> {
        self.reading
            .as_ref()
            .map(|r| gpui::ListState::new(r.lines.len(), gpui::ListAlignment::Top, gpui::px(100.)))
    }
    pub fn line(&self, i: usize) -> &str {
        self.text[self.starts[i]..self.starts.get(i + 1).copied().unwrap_or(self.text.len())]
            .trim_end_matches(['\r', '\n'])
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Source {
    #[default]
    Root,
    Folder(PathBuf),
    Search(String),
    Content(String),
    Changes,
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub ignored: bool,
    pub path: PathBuf,
    pub folder: bool,
    pub status: String,
    pub line: Option<usize>,
    /// One-based UTF-8 character column requested by quick open.  The file
    /// browser currently uses the line for the initial reveal and keeps the
    /// column available for an editor selection when one is opened.
    pub column: Option<usize>,
    pub hit: Option<std::ops::Range<usize>>,
    pub excerpt: String,
}

fn query_match(text: &str, query: &str) -> Option<std::ops::Range<usize>> {
    if query.is_empty() {
        return None;
    }
    if query.is_ascii() {
        let needle = query.as_bytes();
        return text
            .as_bytes()
            .windows(needle.len())
            .position(|part| part.eq_ignore_ascii_case(needle))
            .map(|start| start..start + needle.len());
    }
    text.find(query).map(|start| start..start + query.len())
}

fn content_excerpt(text: &str, query: &str) -> (String, Option<std::ops::Range<usize>>) {
    let text = text.trim_start();
    let hit = query_match(text, query);
    let Some(hit) = hit else {
        let end = text.floor_char_boundary(512.min(text.len()));
        return (text[..end].to_owned(), None);
    };
    let limit = hit.len().max(512).min(1024);
    let mut start = hit.start.saturating_sub((limit - hit.len()) / 3);
    start = text.floor_char_boundary(start);
    let mut end = text.ceil_char_boundary((start + limit).min(text.len()));
    if end < hit.end {
        end = text.ceil_char_boundary(hit.end.min(text.len()));
        start = text.floor_char_boundary(end.saturating_sub(limit));
    }
    let prefix_len = usize::from(start > 0) * '…'.len_utf8();
    let suffix_len = usize::from(end < text.len()) * '…'.len_utf8();
    let mut excerpt = String::with_capacity(prefix_len + end.saturating_sub(start) + suffix_len);
    if start > 0 {
        excerpt.push('…');
    }
    excerpt.push_str(&text[start..end]);
    if end < text.len() {
        excerpt.push('…');
    }
    (
        excerpt,
        Some(
            prefix_len + hit.start.saturating_sub(start)
                ..prefix_len + hit.end.saturating_sub(start),
        ),
    )
}

/// Split a VS Code style quick-open suffix from a fuzzy path query.
///
/// A numeric suffix can supply a line, or a pair can supply line and column.
/// This keeps ordinary names such as `issue:todo` searchable.
fn quick_open_location(query: &str) -> (&str, Option<usize>, Option<usize>) {
    let Some((before_column, column)) = query.rsplit_once(':') else {
        return (query, None, None);
    };
    let Ok(column) = column.parse::<usize>() else {
        return (query, None, None);
    };
    if column == 0 {
        return (query, None, None);
    }
    if let Some((path, line)) = before_column.rsplit_once(':') {
        if !path.is_empty()
            && let Ok(line) = line.parse::<usize>()
            && line > 0
        {
            return (path, Some(line), Some(column));
        }
        return (query, None, None);
    }
    (before_column, Some(column), None)
}
pub fn list(root: &Path, source: &Source, cancel: &dyn Fn() -> bool) -> Result<Vec<Entry>> {
    match source {
        Source::Changes => {
            let changes = git::changes(root, cancel).map_err(|e| anyhow::anyhow!("{e}"))?;
            ensure!(changes.len() <= MAX_ROWS, "改动数量超过上限");
            Ok(changes
                .into_iter()
                .map(|row| Entry {
                    ignored: false,
                    line: None,
                    column: None,
                    hit: None,
                    excerpt: String::new(),
                    path: row.path,
                    folder: false,
                    status: format!(
                        "{} {}",
                        String::from_utf8_lossy(&row.state).trim(),
                        match (row.additions, row.deletions) {
                            (Some(a), Some(d)) => format!("+{a} −{d}"),
                            _ => String::new(),
                        }
                    ),
                })
                .collect())
        }
        Source::Content(q) => {
            let mut rows = Vec::new();
            search::visit_content(root, q, cancel, |path, line, text| {
                let (excerpt, hit) = content_excerpt(text, q);
                rows.push(Entry {
                    ignored: false,
                    path: path.into(),
                    folder: false,
                    line: Some(line),
                    column: None,
                    hit,
                    excerpt,
                    status: String::new(),
                });
            })
            .map_err(|e| anyhow::anyhow!("{e}"))?;
            Ok(rows)
        }
        Source::Search(q) => {
            let (path_query, line, column) = quick_open_location(q.trim());
            Ok(search::matched_paths(root, path_query, cancel)
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .into_iter()
                .map(|path| Entry {
                    ignored: false,
                    line,
                    column,
                    hit: None,
                    excerpt: String::new(),
                    path: path.into(),
                    folder: false,
                    status: String::new(),
                })
                .collect())
        }
        _ => {
            let path = if let Source::Folder(path) = source {
                path.as_path()
            } else {
                Path::new("")
            };
            let fd = directory(root, path)?;
            let mut rows = Vec::new();
            for item in Dir::read_from(&fd)? {
                ensure!(!cancel(), "已取消");
                let item = item?;
                let name = item.file_name();
                if matches!(name.to_bytes(), b"." | b"..") {
                    continue;
                }
                let Ok(meta) = fs::statat(&fd, name, AtFlags::SYMLINK_NOFOLLOW) else {
                    continue;
                };
                let kind = FileType::from_raw_mode(meta.st_mode);
                if !matches!(kind, FileType::Directory | FileType::RegularFile) {
                    continue;
                }
                ensure!(rows.len() < MAX_ROWS, "目录过大，请使用搜索");
                rows.push(Entry {
                    ignored: false,
                    line: None,
                    column: None,
                    hit: None,
                    excerpt: String::new(),
                    path: path.join(std::ffi::OsStr::from_bytes(name.to_bytes())),
                    folder: kind == FileType::Directory,
                    status: String::new(),
                });
            }
            let ignored =
                git::ignored_paths(root, rows.iter().map(|row| row.path.as_path()), cancel)
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
            for row in &mut rows {
                row.ignored = ignored.contains(&row.path);
            }
            rows.sort_unstable_by(|a, b| {
                b.folder
                    .cmp(&a.folder)
                    .then_with(|| {
                        natural_name_cmp(
                            a.path.file_name().unwrap_or_default().as_bytes(),
                            b.path.file_name().unwrap_or_default().as_bytes(),
                        )
                    })
                    .then_with(|| a.path.cmp(&b.path))
            });
            Ok(rows)
        }
    }
}

/// Each expansion loads just its missing children. Invalidated on explicit
/// refresh, re-opening the file browser or saving a file.
#[derive(Default, Clone)]
pub struct Tree {
    pub expanded: HashSet<PathBuf>,
    pub hidden: bool,
    pub ignored: bool,
    cache: HashMap<PathBuf, Arc<Vec<Entry>>>,
}
impl Tree {
    pub fn invalidate(&mut self) {
        self.cache.clear();
    }
    pub fn rows(&mut self, root: &Path, cancel: &dyn Fn() -> bool) -> Result<Vec<Entry>> {
        let mut stack = vec![(PathBuf::new(), 0usize)];
        let mut rows = Vec::new();
        let mut total: usize = self.cache.values().map(|v| v.len()).sum();
        while let Some((folder, offset)) = stack.pop() {
            ensure!(!cancel(), "已取消");
            if !self.cache.contains_key(&folder) {
                let source = if folder.as_os_str().is_empty() {
                    Source::Root
                } else {
                    Source::Folder(folder.clone())
                };
                let children = list(root, &source, cancel)?;
                total += children.len();
                ensure!(total <= MAX_ROWS, "目录过大，请使用搜索");
                self.cache.insert(folder.clone(), Arc::new(children));
            }
            let children = &self.cache[&folder];
            for (index, entry) in children.iter().enumerate().skip(offset) {
                if (!self.hidden
                    && entry
                        .path
                        .file_name()
                        .is_some_and(|name| name.as_bytes().starts_with(b".")))
                    || (!self.ignored && entry.ignored)
                {
                    continue;
                }
                rows.push(entry.clone());
                if entry.folder && self.expanded.contains(&entry.path) {
                    stack.push((folder, index + 1));
                    stack.push((entry.path.clone(), 0));
                    break;
                }
            }
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn regression_quick_open_path_line_and_column() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("src"))?;
        fs::write(dir.path().join("src/hello.rs"), "fn a() {}\nfn hi() {}")?;
        let rows = list(dir.path(), &Source::Search("hello.rs:2:4".into()), &|| {
            false
        })?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].line, Some(2));
        assert_eq!(rows[0].column, Some(4));
        assert_eq!(rows[0].path, Path::new("src/hello.rs"));
        let rows = list(dir.path(), &Source::Search("hello.rs:2".into()), &|| false)?;
        assert_eq!(rows[0].line, Some(2));
        assert_eq!(rows[0].column, None);
        Ok(())
    }
    #[test]
    fn no_link_escape_and_bounded_reads() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        fs::create_dir(root.join("dir"))?;
        fs::write(root.join("dir/file"), "a")?;
        symlink("dir", root.join("alias"))?;
        symlink("dir/file", root.join("link"))?;
        for path in [
            "",
            "../file",
            "/tmp",
            "dir/./file",
            "dir//file",
            "alias/file",
            "link",
        ] {
            assert!(preview(root, Path::new(path), false).is_err());
            assert!(save(root, Path::new(path), "a", "b").is_err());
        }
        for data in [vec![0], vec![255], vec![1; LIMIT + 1]] {
            fs::write(root.join("big"), data)?;
            assert!(preview(root, Path::new("big"), false).is_err());
        }
        assert!(list(root, &Source::Root, &|| true).is_err());
        assert_eq!(list(root, &Source::Root, &|| false)?.len(), 2);
        Ok(())
    }

    #[test]
    fn directory_entries_use_natural_numeric_order() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::create_dir(root.join("folder10"))?;
        fs::create_dir(root.join("folder2"))?;
        fs::write(root.join("file10.rs"), "")?;
        fs::write(root.join("file2.rs"), "")?;

        let rows = list(root, &Source::Root, &|| false)?;
        assert_eq!(
            rows.iter()
                .map(|entry| entry.path.as_path())
                .collect::<Vec<_>>(),
            [
                Path::new("folder2"),
                Path::new("folder10"),
                Path::new("file2.rs"),
                Path::new("file10.rs"),
            ]
        );
        Ok(())
    }

    #[test]
    fn directory_tree_caches_expansion_filters_hidden_and_gitignored_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::create_dir(root.join("src"))?;
        fs::create_dir(root.join("src/nested"))?;
        fs::write(root.join(".gitignore"), "target/\n*.log\n")?;
        fs::write(root.join(".secret"), "hidden")?;
        fs::write(root.join("src/nested/a.rs"), "ok")?;
        fs::write(root.join("src/nested/debug.log"), "ignored")?;
        fs::create_dir(root.join("target"))?;
        let mut tree = Tree::default();
        assert!(
            tree.rows(root, &|| false)?
                .iter()
                .any(|e| e.path == Path::new("target") && !e.ignored)
        );
        assert!(
            std::process::Command::new("/usr/bin/git")
                .env_clear()
                .current_dir(root)
                .args(["init", "--quiet"])
                .status()?
                .success()
        );
        tree.invalidate();
        let before = tree.rows(root, &|| false)?;
        assert_eq!(
            before.iter().map(|e| e.path.as_path()).collect::<Vec<_>>(),
            [Path::new("src")]
        );
        tree.expanded.insert(PathBuf::from("src"));
        assert_eq!(
            tree.rows(root, &|| false)?
                .iter()
                .map(|e| e.path.as_path())
                .collect::<Vec<_>>(),
            [Path::new("src"), Path::new("src/nested")]
        );
        tree.expanded.insert(PathBuf::from("src/nested"));
        let rows = tree.rows(root, &|| false)?;
        assert_eq!(
            rows.iter().map(|e| e.path.as_path()).collect::<Vec<_>>(),
            [
                Path::new("src"),
                Path::new("src/nested"),
                Path::new("src/nested/a.rs")
            ]
        );
        tree.ignored = true;
        tree.hidden = true;
        let rows = tree.rows(root, &|| false)?;
        assert!(
            rows.iter()
                .any(|e| e.ignored && e.path == Path::new("src/nested/debug.log"))
        );
        assert!(rows.iter().any(|e| e.path == Path::new(".secret")));
        assert!(
            rows.iter()
                .any(|e| e.path == Path::new("target") && e.ignored)
        );
        tree.invalidate();
        assert!(tree.rows(root, &|| true).is_err());
        Ok(())
    }

    #[test]
    fn markdown_image_and_svg_previews_have_bounded_source_and_raster_data() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("readme.md"), "# 标题\n\n- 项目\n\n> 引用\n")?;
        let md = preview(dir.path(), Path::new("readme.md"), false)?;
        let reading = md.reading.as_ref().unwrap();
        assert_eq!(reading.lines.len(), 3);
        assert_eq!(&*reading.text, "标题\n•   项目\n引用");
        assert_eq!(reading.lines[0].heading, 1);
        assert_eq!(reading.lines[2].quote, 1);
        fs::write(
            dir.path().join("diagram.svg"),
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="8"><rect width="12" height="8" fill="#5ce1e6"/><image href="file:///etc/passwd" width="12" height="8"/></svg>"##,
        )?;
        let svg = preview(dir.path(), Path::new("diagram.svg"), false)?;
        let image = svg.image.as_ref().unwrap();
        assert_eq!(u32::from(image.size(0).width), 1024);
        assert_eq!(u32::from(image.size(0).height), 683);
        assert_eq!(
            &*svg.text,
            fs::read_to_string(dir.path().join("diagram.svg"))?
        );
        let large = decode_image(
            br#"<svg xmlns="http://www.w3.org/2000/svg" width="50000" height="5000"/>"#,
            true,
        )?;
        assert_eq!(u32::from(large.size(0).width), 3072);
        assert_eq!(u32::from(large.size(0).height), 307);
        fs::write(dir.path().join("broken.svg"), "not svg")?;
        let fallback = preview(dir.path(), Path::new("broken.svg"), false)?;
        assert!(fallback.image.is_none() && &*fallback.text == "not svg");
        Ok(())
    }
    #[test]
    fn content_search_is_bounded_and_cancellable() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("doc.md"), "标题\n命中第二行\n")?;
        symlink("doc.md", dir.path().join("alias"))?;
        let q = Source::Content("命中".to_owned());
        let result = list(dir.path(), &q, &|| false)?;
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].line, Some(2));
        assert_eq!(result[0].excerpt, "命中第二行");
        assert_eq!(result[0].hit, Some(0..6));
        assert!(list(dir.path(), &q, &|| true).is_err());
        assert!(list(dir.path(), &Source::Content("x".repeat(1025)), &|| false).is_err());
        Ok(())
    }
    #[test]
    fn library_reader_is_bounded_cancellable_and_separate_from_project_io() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        for name in ["lib.rs", "foo.go", "api.py", "types.pyi"] {
            let path = root.join(name);
            fs::write(&path, "test\n")?;
            let doc = library_preview(&path, &|| false)?;
            assert!(doc.is_library());
            assert_eq!(doc.line(0), "test");
            assert!(library_preview(&path, &|| true).is_err());
            assert!(preview(&root, &path, false).is_err());
            assert!(save(&root, &path, "test\n", "change").is_err());
            assert_eq!(fs::read_to_string(&path)?, "test\n");
        }
        symlink("lib.rs", root.join("link.rs"))?;
        assert!(library_preview(&root.join("link.rs"), &|| false).is_err());
        fs::write(root.join("large.rs"), vec![b'a'; LIMIT + 1])?;
        assert!(library_preview(&root.join("large.rs"), &|| false).is_err());
        fs::write(root.join("binary.rs"), [0u8])?;
        assert!(library_preview(&root.join("binary.rs"), &|| false).is_err());
        Ok(())
    }

    #[test]
    fn save_preserves_mode_and_rejects_conflicts() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let path = Path::new("换行\n.txt");
        fs::write(root.join(path), "a")?;
        fs::set_permissions(root.join(path), fs::Permissions::from_mode(0o750))?;
        save(root, path, "a", "中文\nb")?;
        assert!(save(root, path, "a", "oops").is_err());
        assert_eq!(
            fs::metadata(root.join(path))?.permissions().mode() & 0o777,
            0o750
        );
        assert_eq!(preview(root, path, false)?.line(0), "中文");
        assert_eq!(fs::read_dir(root)?.count(), 1);
        Ok(())
    }
}
