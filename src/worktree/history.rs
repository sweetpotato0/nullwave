//! Worktree hints from live tool calls and append-only Codex JSONL files.
//! Commands are data only. Never evaluate a shell or read its environment.
use super::{check, GitResult};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

const LINE_LIMIT: usize = 1024 * 1024;
const MAX_PATHS: usize = 256;
const MAX_COMMAND: usize = 128 * 1024;
const MAX_HISTORY: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Command {
    Text(String),
    Args(Vec<String>),
}

#[derive(Default)]
pub(super) struct Hints {
    paths: Vec<PathBuf>,
    seen: HashSet<PathBuf>,
    changed: bool,
}

impl Hints {
    fn add(&mut self, path: PathBuf) {
        if !path.is_absolute() || path.as_os_str().len() > 4096 || !self.seen.insert(path.clone()) {
            return;
        }
        if self.paths.len() == MAX_PATHS {
            self.seen.remove(&self.paths.remove(0));
        }
        self.paths.push(path);
        self.changed = true;
    }

    // Track one live session separately from the sidebar's rollout cache.
    // Do not send paths back over the bridge for a repeated tool event.
    pub(super) fn record(
        &mut self,
        command: Option<Command>,
        cwd: Option<&str>,
        changed: &[String],
    ) -> Option<&[PathBuf]> {
        self.changed = false;
        let cwd = cwd.and_then(directory);
        if let Some(dir) = cwd.as_ref() {
            self.add(dir.clone());
        }
        if let Some(cmd) = command {
            self.command(&cmd, cwd.as_deref());
        }
        for path in changed.iter().rev().take(MAX_PATHS).rev() {
            if let Some(path) = resolve(path, cwd.as_deref()) {
                if let Some(parent) = path.parent() {
                    self.add(parent.to_owned());
                }
            }
        }
        self.changed.then_some(&self.paths)
    }

    fn command(&mut self, command: &Command, cwd: Option<&Path>) {
        match command {
            Command::Text(text) => self.shell(text, cwd, 0),
            Command::Args(args) => self.words(args, cwd, 0),
        }
    }

    fn shell(&mut self, text: &str, cwd: Option<&Path>, depth: usize) {
        if depth > 4
            || text.len() > MAX_COMMAND
            || (!text.contains("-C") && !text.contains("worktree"))
        {
            return;
        }
        let mut words = Vec::new();
        let mut word = String::new();
        let mut escaped = false;
        let mut quote = None;
        for c in text.chars().chain([' ']) {
            if escaped {
                word.push(c);
                escaped = false;
            } else if c == '\\' && quote != Some('\'') {
                escaped = true;
            } else if let Some(q) = quote {
                if q == c {
                    quote = None;
                } else {
                    word.push(c);
                }
            } else if c == '\'' || c == '"' {
                quote = Some(c);
            } else if c.is_whitespace() || matches!(c, ';' | '|' | '&') {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            } else {
                word.push(c);
            }
        }
        // Bound total expansion as well as each individual command.
        let mut variables: HashMap<&str, &str> = HashMap::new();
        let mut budget = MAX_COMMAND;
        for word in &mut words {
            if word.contains('$') {
                let mut expanded = String::new();
                let mut rest = word.as_str();
                while let Some((before, tail)) = rest.split_once('$') {
                    expanded.push_str(before);
                    let name = tail.strip_prefix('{').unwrap_or(tail);
                    let len = name
                        .bytes()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                        .count();
                    if let Some(value) = variables.get(&name[..len]) {
                        expanded.push_str(value);
                        rest = &name[len..];
                        if tail.starts_with('{') {
                            rest = rest.strip_prefix('}').unwrap_or(rest);
                        }
                    } else {
                        expanded.push('$');
                        rest = tail;
                    }
                    if expanded.len() > budget {
                        return;
                    }
                }
                expanded.push_str(rest);
                if expanded.len() > budget {
                    return;
                }
                budget -= expanded.len();
                *word = expanded;
            }
            if let Some((key, value)) = word.split_once('=') {
                if !key.is_empty() && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
                    variables.insert(key, value);
                }
            }
        }
        self.words(&words, cwd, depth);
    }

    fn words(&mut self, words: &[String], cwd: Option<&Path>, depth: usize) {
        for (i, word) in words.iter().enumerate() {
            let tail = &words[i + 1..];
            match word.as_str() {
                "-c" | "-lc" | "-ilc" => {
                    if let Some(script) = tail.first() {
                        self.shell(script, cwd, depth + 1);
                    }
                }
                "-C" => {
                    if let Some(path) = tail.first().and_then(|p| resolve(p, cwd)) {
                        self.add(path);
                    }
                }
                _ if word.rsplit('/').next() == Some("git") => {
                    if let Some(path) = add_target(tail, cwd) {
                        self.add(path);
                    }
                }
                _ => {}
            }
        }
    }
}

fn add_target(mut args: &[String], cwd: Option<&Path>) -> Option<PathBuf> {
    let mut base = cwd.map(Path::to_owned);
    while let Some(option) = args.first() {
        let step = match option.as_str() {
            "-C" => {
                base = resolve(args.get(1)?, base.as_deref());
                2
            }
            "-c" | "--config-env" | "--git-dir" | "--work-tree" | "--namespace" | "--exec-path" => {
                2
            }
            "--" => {
                args = &args[1..];
                break;
            }
            s if s.starts_with("-C") => {
                base = resolve(&s[2..], base.as_deref());
                1
            }
            s if s.starts_with('-') => 1,
            _ => break,
        };
        args = args.get(step..)?;
    }
    if args.first()? != "worktree" || args.get(1)? != "add" {
        return None;
    }
    args = &args[2..];
    while let Some(option) = args.first() {
        let step = match option.as_str() {
            "-b" | "-B" | "--branch" | "--reason" => 2,
            "--" => {
                args = &args[1..];
                break;
            }
            s if s.starts_with('-') => 1,
            _ => break,
        };
        args = args.get(step..)?;
    }
    resolve(args.first()?, base.as_deref())
}

fn resolve(path: &str, base: Option<&Path>) -> Option<PathBuf> {
    if path.is_empty() || path == "-" || path.contains('\0') || path.len() > 4096 {
        return None;
    }
    let path = Path::new(path);
    let full = if path.is_absolute() {
        path.to_owned()
    } else {
        base?.join(path)
    };
    let mut result = PathBuf::new();
    for component in full.components() {
        match component {
            Component::ParentDir => {
                result.pop();
            }
            c => result.push(c),
        }
    }
    Some(result)
}

pub(super) fn directories(command: &Command, cwd: Option<&Path>) -> Vec<PathBuf> {
    let mut hints = Hints::default();
    hints.command(command, cwd);
    hints.paths
}

fn directory(value: &str) -> Option<PathBuf> {
    let Some(encoded) = value.strip_prefix("file://") else {
        return resolve(value, None);
    };
    let encoded = if encoded.starts_with("localhost/") {
        &encoded["localhost".len()..]
    } else {
        encoded
    };
    let mut bytes = encoded.bytes();
    let mut path = Vec::new();
    while let Some(byte) = bytes.next() {
        path.push(if byte == b'%' {
            let high = (bytes.next()? as char).to_digit(16)?;
            let low = (bytes.next()? as char).to_digit(16)?;
            (high * 16 + low) as u8
        } else {
            byte
        });
    }
    resolve(std::str::from_utf8(&path).ok()?, None)
}

// Custom tool calls contain JS source with a quoted cmd property. Only
// extract string literals, including backslash-escaped quotes.
fn commands(mut source: &str, mut accept: impl FnMut(&str)) {
    while let Some((_, rest)) = source.split_once("cmd") {
        source = rest;
        let key = rest.trim_start_matches(['"', '\'']).trim_start();
        let Some(value) = key.strip_prefix(':').map(str::trim_start) else {
            continue;
        };
        let Some(quote @ (b'"' | b'\'')) = value.bytes().next() else {
            continue;
        };
        let mut escaped = false;
        let end = value.bytes().skip(1).position(|b| {
            if escaped {
                escaped = false;
                return false;
            }
            if b == b'\\' {
                escaped = true;
            }
            b == quote
        });
        let Some(end) = end else {
            break;
        };
        let raw = &value[1..end + 1];
        if quote == b'"' {
            if let Ok(command) = serde_json::from_str::<String>(&value[..end + 2]) {
                accept(&command);
            } else {
                accept(raw);
            }
        } else {
            accept(&raw.replace("\\'", "'"));
        }
        source = &value[end + 2..];
    }
}

#[derive(Deserialize)]
struct Event {
    payload: Payload,
}
#[derive(Deserialize)]
struct Payload {
    #[serde(rename = "type")]
    kind: Option<String>,
    item: Option<Item>,
    input: Option<String>,
}
#[derive(Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: String,
    cwd: Option<String>,
    command: Option<Command>,
}

fn consume(line: &[u8], cwd: Option<&Path>, hints: &mut Hints) {
    if !line
        .windows(5)
        .any(|w| w == b"\"cwd\"" || w == b"custo" || w == b"\"comm")
    {
        return;
    }
    let Ok(event) = serde_json::from_slice::<Event>(line) else {
        return;
    };
    if let Some(item) = event.payload.item {
        if item.kind.eq_ignore_ascii_case("commandExecution")
            || item.kind.eq_ignore_ascii_case("fileChange")
        {
            let dir = item.cwd.as_deref().and_then(directory);
            let base = dir.as_deref().or(cwd);
            if let Some(path) = base {
                hints.add(path.to_owned());
            }
            if let Some(command) = item.command {
                hints.command(&command, base);
            }
        }
    }
    if event.payload.kind.as_deref() == Some("custom_tool_call") {
        if let Some(input) = event.payload.input {
            commands(&input, |cmd| hints.shell(cmd, cwd, 0));
        }
    }
}

#[derive(Default)]
pub(super) struct Rollout {
    identity: (u64, u64),
    size: u64,
    modified: (i64, i64),
    offset: u64,
    cwd: Option<PathBuf>,
    hints: Hints,
}

impl Rollout {
    pub(super) fn update(
        &mut self,
        path: &Path,
        cwd: Option<&Path>,
        cancel: &dyn Fn() -> bool,
    ) -> GitResult<&[PathBuf]> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err("无效的会话记录".into());
        }
        let id = (meta.dev(), meta.ino());
        let modified = (meta.mtime(), meta.mtime_nsec());
        if id == self.identity && cwd == self.cwd.as_deref() && modified >= self.modified {
            if self.size == meta.len() && modified == self.modified {
                return Ok(&self.hints.paths);
            }
            if meta.len() <= self.size {
                *self = Self::default();
            }
        } else {
            *self = Self::default();
        }
        let mut hints = Hints::default();
        let offset = scan(file, self.offset, meta.len(), cwd, cancel, &mut hints)?;
        for path in hints.paths {
            self.hints.add(path);
        }
        self.identity = id;
        self.size = meta.len();
        self.modified = modified;
        self.cwd = cwd.map(Path::to_owned);
        self.offset = offset;
        Ok(&self.hints.paths)
    }
}

// Commit only complete lines. A partial last event is retried on the next
// append. Skip oversized lines without retaining their contents.
fn scan(
    mut file: File,
    offset: u64,
    size: u64,
    cwd: Option<&Path>,
    cancel: &dyn Fn() -> bool,
    hints: &mut Hints,
) -> GitResult<u64> {
    let start = offset.max(size.saturating_sub(MAX_HISTORY));
    file.seek(SeekFrom::Start(start))?;
    let mut input = BufReader::with_capacity(65536, file.take(size - start));
    let mut line = Vec::new();
    let mut skip = start != offset;
    let mut pos = start;
    let mut complete = offset;
    loop {
        check(cancel)?;
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            return Ok(complete);
        }
        let mut used = 0;
        for piece in buf.split_inclusive(|&b| b == b'\n') {
            used += piece.len();
            pos += piece.len() as u64;
            skip |= line.len() + piece.len() > LINE_LIMIT;
            if !skip {
                line.extend_from_slice(piece);
            }
            if piece.last() == Some(&b'\n') {
                if !skip {
                    consume(&line, cwd, hints);
                }
                complete = pos;
                line.clear();
                skip = false;
            }
        }
        input.consume(used);
    }
}
