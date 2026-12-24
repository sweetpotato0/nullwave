use anyhow::{Context, Result, ensure};
use std::path::{Component, Path, PathBuf};

fn positive(s: &str) -> Option<usize> {
    s.parse::<usize>().ok().filter(|n| *n > 0)
}

/// Parse location metadata before percent decoding, so %23 and %3A remain
/// literal filename characters. The reader still walks each component with
/// O_NOFOLLOW after this lexical check.
pub(super) fn resolve(
    root: &Path,
    document: Option<&Path>,
    url: &str,
) -> Result<(PathBuf, Option<usize>)> {
    ensure!(
        url.len() <= 8192 && !url.starts_with("//"),
        "无效的文件引用"
    );
    let (part, fragment) = url.split_once('#').unwrap_or((url, ""));
    let part = part.split('?').next().unwrap();
    let path = if let Some(file) = part.strip_prefix("file://") {
        let file = file
            .strip_prefix("localhost/")
            .map(|_| &file["localhost".len()..])
            .unwrap_or(file);
        ensure!(
            file.starts_with('/') && !file.starts_with("//"),
            "仅支持本机文件"
        );
        file
    } else {
        part
    };
    let mut line = fragment
        .strip_prefix('L')
        .and_then(|s| positive(s.split(['C', '-']).next()?));
    let mut raw = path;
    if let Some((stem, n)) = raw.rsplit_once(':')
        && let Some(last) = positive(n)
    {
        raw = stem;
        if let Some((prefix, n)) = stem.rsplit_once(':')
            && let Some(first) = positive(n)
        {
            raw = prefix;
            line.get_or_insert(first);
        } else {
            line.get_or_insert(last);
        }
    }
    ensure!(
        !raw.split('/').next().unwrap_or_default().contains(':'),
        "不支持此链接类型"
    );
    let decoded = percent_encoding::percent_decode_str(raw).decode_utf8()?;
    let path = Path::new(decoded.as_ref());
    let mut relative = PathBuf::new();
    let inside = "文件引用超出当前项目";
    let tail = if path.is_absolute() {
        path.strip_prefix(root).context(inside)?
    } else if decoded.is_empty() {
        ensure!(line.is_some(), "文件引用为空");
        document.context("文件引用为空")?
    } else {
        if let Some(parent) = document.and_then(Path::parent) {
            relative.push(parent);
        }
        path
    };
    for component in tail.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => ensure!(relative.pop(), inside),
            Component::Normal(name) => relative.push(name),
            _ => anyhow::bail!(inside),
        }
    }
    super::files::validate(&relative)?;
    Ok((relative, line))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relative_links_stay_inside_project() {
        let link = |s| resolve(Path::new("/repo"), Some(Path::new("docs/a.md")), s);
        for (src, path, line) in [
            ("../src/中文%20a.rs#L19C2-L28", "src/中文 a.rs", Some(19)),
            ("file://localhost/repo/name.rs:15:3", "name.rs", Some(15)),
            ("data%23L15%3A2", "docs/data#L15:2", None),
            ("#L7", "docs/a.md", Some(7)),
            ("/repo/README.md:2", "README.md", Some(2)),
        ] {
            assert_eq!(link(src).unwrap(), (PathBuf::from(path), line));
        }
        for path in [
            "file://host/repo/a",
            "//host/other",
            "/repo2/name",
            "/repo/../../file",
            "..%2f%2e%2e/private",
            "%00",
            "javascript:alert(1)",
            "https://host/x",
        ] {
            assert!(link(path).is_err(), "{path}");
        }
    }
}
