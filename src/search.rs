use std::collections::BinaryHeap;
use std::error::Error;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

type SearchResult<T> = Result<T, Box<dyn Error>>;
const FILE_LIMIT: usize = 100;
const CONTENT_LIMIT: usize = 200;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_VISITED: usize = 250_000;
const MAX_CONTENT_OUTPUT: usize = 8 * 1024 * 1024;
const MAX_CONTENT_LINE_BYTES: usize = 16 * 1024;
const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "build", "dist", ".build"];

fn walk_files<F>(
    root: &Path,
    dir: &Path,
    visited: &mut usize,
    cancel: &dyn Fn() -> bool,
    callback: &mut F,
) -> SearchResult<bool>
where
    F: FnMut(&Path, &str) -> SearchResult<bool>,
{
    if cancel() {
        return Err("已取消搜索".into());
    }
    // Charge each entry once, before allocating even when one directory has
    // hundreds of thousands of children. Keep the same lexical DFS order.
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)?.take(MAX_VISITED - *visited).flatten() {
        *visited += 1;
        if *visited % 256 == 0 && cancel() {
            return Err("已取消搜索".into());
        }
        let ty = entry.file_type()?;
        if !ty.is_file() && !ty.is_dir() {
            continue;
        }
        let name = entry.file_name();
        if ty.is_dir() && name.to_str().is_some_and(|s| SKIP_DIRS.contains(&s)) {
            continue;
        }
        entries.push((name, ty.is_dir()));
    }
    entries.sort_unstable();
    for (index, (name, directory)) in entries.into_iter().enumerate() {
        if index % 128 == 0 && cancel() {
            return Err("已取消搜索".into());
        }
        let path = dir.join(name);
        if directory {
            if *visited < MAX_VISITED && !walk_files(root, &path, visited, cancel, callback)? {
                return Ok(false);
            }
        } else {
            let relative = path.strip_prefix(root)?.to_string_lossy();
            if !callback(&path, &relative)? {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

// Lowercase ASCII in one reusable buffer. Preserve Rust's full contextual
// Unicode lowercase rules for non-ASCII lines and filenames.
fn lowercase<'a>(text: &'a str, scratch: &'a mut String) -> &'a str {
    if !text.is_ascii() {
        *scratch = text.to_lowercase();
    } else if text.as_bytes().iter().any(u8::is_ascii_uppercase) {
        scratch.clear();
        scratch.push_str(text);
        scratch.make_ascii_lowercase();
    } else {
        return text;
    }
    scratch
}

#[cfg(test)]
fn fuzzy_score(candidate: &str, query: &str) -> Option<i64> {
    let c = candidate.to_lowercase();
    let q = query.to_lowercase();
    fuzzy_score_lowered(&c, &q)
}

fn fuzzy_score_lowered(candidate: &str, query: &str) -> Option<i64> {
    let mut cursor = 0usize;
    let mut score = 0i64;
    for ch in query.chars() {
        let found = candidate[cursor..]
            .char_indices()
            .find(|(_, v)| *v == ch)
            .map(|(i, _)| cursor + i)?;

        // Lower scores are better. Penalize skipped characters and reward
        // matches at the start of the path, after a path/name separator, or
        // directly beside the previous matched character. The old scorer
        // added these bonuses as positive values, which inverted the ranking
        // because the result heap keeps the smallest scores.
        let previous = (found > 0)
            .then(|| candidate[..found].chars().next_back())
            .flatten();
        if found == 0 || (cursor == 0 && previous.is_some_and(is_path_separator)) {
            score -= 24;
        } else {
            let previous = previous?;
            let gap = candidate[cursor..found].chars().count();
            score += (gap as i64) * 8;
            if is_path_separator(previous) {
                score -= 12;
            } else if gap == 0 {
                score -= 8;
            } else {
                score += 4;
            }
        }
        cursor = found + ch.len_utf8();
    }
    Some(score + candidate.len() as i64 / 100)
}

fn is_path_separator(character: char) -> bool {
    matches!(character, '/' | '\\' | '_' | '-' | '.' | ' ' | ':')
}

fn source_offset_for_lowered(haystack: &str, lowered_offset: usize) -> usize {
    let mut offset = 0;
    for (source_offset, character) in haystack.char_indices() {
        offset += character.to_lowercase().map(char::len_utf8).sum::<usize>();
        if offset > lowered_offset {
            return source_offset;
        }
    }
    haystack.len()
}

fn field(out: &mut Vec<u8>, value: &[u8]) {
    out.extend_from_slice(value.len().to_string().as_bytes());
    out.push(b':');
    out.extend_from_slice(value);
}

pub fn files(root: &Path, query: &str) -> SearchResult<Vec<u8>> {
    let mut out = Vec::new();
    for path in matched_paths(root, query, &|| false)? {
        field(&mut out, path.as_bytes());
    }
    Ok(out)
}

pub fn matched_paths(
    root: &Path,
    query: &str,
    cancel: &dyn Fn() -> bool,
) -> SearchResult<Vec<String>> {
    if query.len() > 1024 {
        return Err("搜索内容过长。".into());
    }
    // Keep the best bounded result set while walking. The max-heap exposes
    // the highest score, then the last lexical path, so a better candidate
    // can replace that worst retained row.
    let mut rows = BinaryHeap::<(i64, String)>::with_capacity(FILE_LIMIT);
    let mut scratch = String::new();
    let mut visited = 0;
    let query = query.trim().to_lowercase();
    walk_files(root, root, &mut visited, cancel, &mut |_, relative| {
        let score = if query.is_empty() {
            0
        } else {
            let candidate = lowercase(relative, &mut scratch);
            let Some(score) = fuzzy_score_lowered(candidate, &query) else {
                return Ok(true);
            };
            score
        };
        if rows.len() == FILE_LIMIT {
            let (worst, path) = rows.peek().unwrap();
            if score > *worst || (score == *worst && relative >= path.as_str()) {
                return Ok(true);
            }
            rows.pop();
        }
        rows.push((score, relative.to_owned()));
        Ok(true)
    })?;
    Ok(rows
        .into_sorted_vec()
        .into_iter()
        .map(|(_, path)| path)
        .collect())
}

pub fn content(root: &Path, query: &str) -> SearchResult<Vec<u8>> {
    let mut out = Vec::new();
    visit_content(root, query, &|| false, |path, line, text| {
        field(&mut out, path.as_bytes());
        field(&mut out, line.to_string().as_bytes());
        field(&mut out, text.as_bytes());
    })?;
    Ok(out)
}

pub fn visit_content(
    root: &Path,
    query: &str,
    cancel: &dyn Fn() -> bool,
    mut emit: impl FnMut(&str, usize, &str),
) -> SearchResult<()> {
    if query.trim().is_empty() {
        return Ok(());
    }
    if query.len() > 1024 {
        return Err("搜索内容过长。".into());
    }
    let mut visited = 0;
    let needle = query.to_lowercase();
    let mut output_bytes = 0usize;
    let mut count = 0;
    let mut line = Vec::new();
    let mut scratch = String::new();
    walk_files(root, root, &mut visited, cancel, &mut |full, path| {
        if cancel() {
            return Err("已取消搜索".into());
        }
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(full)
        else {
            return Ok(true);
        };
        if !file
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE_BYTES)
        {
            return Ok(true);
        }
        let mut limited = BufReader::new(file.take(MAX_FILE_BYTES));
        let mut line_no = 0usize;
        loop {
            line.clear();
            match limited.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            line_no += 1;
            if line_no % 512 == 0 && cancel() {
                return Err("已取消搜索".into());
            }
            if line.contains(&0) {
                return Ok(true);
            }
            let decoded = String::from_utf8_lossy(&line);
            let text = decoded.trim_end();
            let Some(found) = lowercase(text, &mut scratch).find(&needle) else {
                continue;
            };
            let excerpt;
            let text = if text.len() > MAX_CONTENT_LINE_BYTES {
                let match_start = if text.is_ascii() {
                    found
                } else {
                    source_offset_for_lowered(text, found)
                };
                let mut start = match_start.saturating_sub(MAX_CONTENT_LINE_BYTES / 4);
                while !text.is_char_boundary(start) {
                    start += 1;
                }
                let prefix = if start > 0 { "…" } else { "" };
                let mut end =
                    (start + MAX_CONTENT_LINE_BYTES - prefix.len() - "…".len()).min(text.len());
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                let suffix = if end < text.len() { "…" } else { "" };
                excerpt = format!("{prefix}{}{suffix}", &text[start..end]);
                &excerpt
            } else {
                text
            };
            output_bytes += path.len() + text.len() + 40;
            if output_bytes > MAX_CONTENT_OUTPUT {
                return Ok(false);
            }
            emit(path, line_no, text);
            count += 1;
            if count >= CONTENT_LIMIT {
                return Ok(false);
            }
        }
        Ok(true)
    })?;
    Ok(())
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
        assert!(fuzzy_score("中文", "中文") < fuzzy_score("中x文", "中文"));
    }

    #[test]
    fn fuzzy_ranking_prefers_contiguous_and_path_boundary_matches() {
        let contiguous = fuzzy_score("abc.rs", "abc").unwrap();
        let separated = fuzzy_score("a_b_c.rs", "abc").unwrap();
        let sparse = fuzzy_score("a---long---b---long---c.rs", "abc").unwrap();
        assert!(
            contiguous < separated,
            "{contiguous} should beat {separated}"
        );
        assert!(separated < sparse, "{separated} should beat {sparse}");

        let path_boundary = fuzzy_score("src/foo.rs", "sf").unwrap();
        let mid_name = fuzzy_score("src/somefile.rs", "sf").unwrap();
        assert!(
            path_boundary < mid_name,
            "{path_boundary} should beat {mid_name}"
        );
    }

    #[test]
    fn file_search_returns_the_best_fuzzy_match_first() {
        let f = Fixture::new();
        fs::write(f.0.join("a---long---b---long---c.rs"), "").unwrap();
        fs::write(f.0.join("a_b_c.rs"), "").unwrap();
        fs::create_dir(f.0.join("src")).unwrap();
        fs::write(f.0.join("src/abc.rs"), "").unwrap();
        fs::write(f.0.join("abc.rs"), "").unwrap();

        let names = matched_paths(&f.0, "abc", &|| false).unwrap();
        assert_eq!(names.first().map(String::as_str), Some("abc.rs"));
        assert_eq!(names.get(1).map(String::as_str), Some("src/abc.rs"));
    }

    #[test]
    fn file_search_keeps_the_best_hundred_in_stable_order() {
        let f = Fixture::new();
        for index in (0..125).rev() {
            fs::write(f.0.join(format!("file-{index:03}.txt")), "").unwrap();
        }
        let names = fields(&files(&f.0, "").unwrap());
        assert_eq!(names.len(), FILE_LIMIT);
        assert_eq!(names.first().map(String::as_str), Some("file-000.txt"));
        assert_eq!(names.last().map(String::as_str), Some("file-099.txt"));
    }

    #[test]
    fn high_scoring_late_path_displaces_worst_match_and_ignores_links() {
        let f = Fixture::new();
        let root = f.0.join("build");
        fs::create_dir_all(root.join("target")).unwrap();
        for index in 0..120 {
            fs::write(root.join(format!("a{index:03}z-i-p")), "").unwrap();
        }
        fs::write(root.join("zip"), "find").unwrap();
        fs::write(root.join("target/zip"), "find").unwrap();
        std::os::unix::fs::symlink(root.join("zip"), root.join("zip-link")).unwrap();
        let names = fields(&files(&root, "zip").unwrap());
        assert_eq!(names.len(), FILE_LIMIT);
        assert_eq!(names[0], "zip");
        assert_eq!(names.last().unwrap(), "a098z-i-p");
        assert_eq!(
            fields(&content(&root, "find").unwrap()),
            ["zip", "1", "find"]
        );
    }

    #[test]
    fn unicode_excerpt_and_result_limit_preserve_complete_rows() {
        let f = Fixture::new();
        let text = format!(
            "{}匹配{}\n{}",
            "İ".repeat(24000),
            "文".repeat(9000),
            "匹配\n".repeat(220)
        );
        fs::write(f.0.join("多行.txt"), text).unwrap();
        let hits = fields(&content(&f.0, "匹配").unwrap());
        assert_eq!(hits.len(), CONTENT_LIMIT * 3);
        assert!(hits[2].len() <= MAX_CONTENT_LINE_BYTES && hits[2].contains("匹配"));
        assert_eq!(&hits[hits.len() - 3..], ["多行.txt", "200", "匹配"]);
    }

    #[test]
    fn cancellation_during_a_single_file_stops_before_the_next_match() {
        let f = Fixture::new();
        fs::write(
            f.0.join("log"),
            format!("hit\n{}hit\n", "line\n".repeat(1024)),
        )
        .unwrap();
        let hits = std::cell::Cell::new(0);
        let result = visit_content(&f.0, "hit", &|| hits.get() > 0, |_, _, _| {
            hits.set(hits.get() + 1)
        });
        assert!(result.is_err());
        assert_eq!(hits.get(), 1);
        assert!(matched_paths(&f.0, "", &|| true).is_err());
    }

    #[test]
    fn content_search_keeps_long_match_summaries_bounded() {
        let f = Fixture::new();
        let text = format!("{}NEEDLE{}", "x".repeat(24_000), "y".repeat(24_000));
        fs::write(f.0.join("long.txt"), text).unwrap();
        let row = fields(&content(&f.0, "needle").unwrap());
        assert_eq!(row.len(), 3);
        assert!(row[2].len() <= MAX_CONTENT_LINE_BYTES);
        assert!(row[2].contains("NEEDLE"));
        assert!(row[2].starts_with('…') && row[2].ends_with('…'));
    }
}
