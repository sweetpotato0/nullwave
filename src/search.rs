use std::error::Error;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

type SearchResult<T> = Result<T, Box<dyn Error>>;
const FILE_LIMIT: usize = 100;
const CONTENT_LIMIT: usize = 200;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_VISITED: usize = 250_000;
const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "build", "dist", ".build"];

fn ignored(path: &Path) -> bool {
    path.components()
        .filter_map(|c| c.as_os_str().to_str())
        .any(|part| SKIP_DIRS.contains(&part))
}

fn collect(
    root: &Path,
    dir: &Path,
    query: &str,
    output: &mut Vec<(i64, String)>,
    visited: &mut usize,
) -> SearchResult<()> {
    if *visited >= MAX_VISITED {
        return Ok(());
    }
    let mut entries = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        *visited += 1;
        if *visited > MAX_VISITED {
            break;
        }
        let path = entry.path();
        let relative = path
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        let ty = entry.file_type()?;
        if ty.is_symlink() || ignored(&path) {
            continue;
        }
        if ty.is_dir() {
            collect(root, &path, query, output, visited)?;
            continue;
        }
        if !ty.is_file() {
            continue;
        }
        if !query.is_empty() {
            let Some(score) = fuzzy_score(&relative, query) else {
                continue;
            };
            output.push((score, relative));
        } else {
            output.push((0, relative));
        }
    }
    Ok(())
}

fn fuzzy_score(candidate: &str, query: &str) -> Option<i64> {
    let c = candidate.to_lowercase();
    let q = query.to_lowercase();
    let mut ci = 0usize;
    let mut last = None;
    let mut score = 0i64;
    for ch in q.chars() {
        let found = c[ci..]
            .char_indices()
            .find(|(_, v)| *v == ch)
            .map(|(i, _)| ci + i)?;
        score += if last.map(|p| found == p + 1).unwrap_or(false) {
            12
        } else {
            1
        };
        if found == 0
            || c.as_bytes()
                .get(found.wrapping_sub(1))
                .is_some_and(|b| b"/_-.".contains(b))
        {
            score += 5;
        }
        last = Some(found);
        ci = found + ch.len_utf8();
    }
    Some(score - c.len() as i64 / 20)
}

fn field(out: &mut Vec<u8>, value: &[u8]) {
    out.extend_from_slice(value.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(value);
}

pub fn files(root: &Path, query: &str) -> SearchResult<Vec<u8>> {
    if query.len() > 1024 {
        return Err("搜索内容过长。".into());
    }
    let mut rows = Vec::new();
    let mut visited = 0;
    collect(root, root, query.trim(), &mut rows, &mut visited)?;
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut out = Vec::new();
    for (_, path) in rows.into_iter().take(FILE_LIMIT) {
        field(&mut out, path.as_bytes());
    }
    Ok(out)
}

pub fn content(root: &Path, query: &str) -> SearchResult<Vec<u8>> {
    if query.trim().is_empty() {
        return Ok(Vec::new());
    }
    if query.len() > 1024 {
        return Err("搜索内容过长。".into());
    }
    let mut paths = Vec::new();
    let mut visited = 0;
    collect(root, root, "", &mut paths, &mut visited)?;
    let needle = query.to_lowercase();
    let mut out = Vec::new();
    let mut count = 0;
    'files: for (_, path) in paths {
        if count >= CONTENT_LIMIT {
            break;
        }
        let full = root.join(&path);
        let meta = match fs::symlink_metadata(&full) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.len() > MAX_FILE_BYTES {
            continue;
        }
        let file = match File::open(&full) {
            Ok(f) => f,
            Err(_) => continue,
        };
        let reader = BufReader::new(file);
        let mut limited = reader.take(MAX_FILE_BYTES);
        let mut line = Vec::new();
        let mut line_no = 0usize;
        loop {
            line.clear();
            match limited.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            line_no += 1;
            if line.contains(&0) {
                continue 'files;
            }
            let text = String::from_utf8_lossy(&line).trim_end().to_owned();
            if text.to_lowercase().contains(&needle) {
                field(&mut out, path.as_bytes());
                field(&mut out, line_no.to_string().as_bytes());
                field(&mut out, text.as_bytes());
                count += 1;
                if count >= CONTENT_LIMIT {
                    break 'files;
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static N: AtomicU64 = AtomicU64::new(0);
            let p = std::env::temp_dir().join(format!(
                "nw-search-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn fields(mut data: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        while !data.is_empty() {
            let colon = data.iter().position(|b| *b == b':').unwrap();
            let n = std::str::from_utf8(&data[..colon])
                .unwrap()
                .parse::<usize>()
                .unwrap();
            data = &data[colon + 1..];
            out.push(String::from_utf8_lossy(&data[..n]).into_owned());
            data = &data[n..];
        }
        out
    }
    #[test]
    fn fuzzy_path_search_and_content_results_are_bounded_and_structured() {
        let f = Fixture::new();
        fs::create_dir_all(f.0.join("src")).unwrap();
        fs::write(f.0.join("src/SomeFile.swift"), "hello search world\n").unwrap();
        fs::write(f.0.join("ignored.txt"), "searchable\n").unwrap();
        let names = fields(&files(&f.0, "sfsw").unwrap());
        assert_eq!(names, vec!["src/SomeFile.swift"]);
        let hits = fields(&content(&f.0, "SEARCH").unwrap());
        assert_eq!(hits.len(), 6);
        assert!(hits
            .chunks_exact(3)
            .any(|row| row == ["src/SomeFile.swift", "1", "hello search world"]));
        assert!(hits
            .chunks_exact(3)
            .any(|row| row == ["ignored.txt", "1", "searchable"]));
    }
    #[test]
    fn fuzzy_matching_requires_subsequence() {
        assert!(fuzzy_score("src/SomeFile.swift", "sfsw").is_some());
        assert!(fuzzy_score("abc", "az").is_none());
    }
}
