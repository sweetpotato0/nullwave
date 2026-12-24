use std::error::Error;
use std::fs;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path};
use std::process::{Command, Stdio};
use std::time::Duration;
#[cfg(test)]
use std::time::Instant;

const STATUS_LIMIT: usize = 4 * 1024 * 1024;
const DIFF_LIMIT: usize = 512 * 1024;
const BLAME_LIMIT: usize = 32 * 1024 * 1024;
const HISTORY_LIMIT: usize = 2 * 1024 * 1024;
const FILE_LIMIT: u64 = 8 * 1024 * 1024;
const TRUNCATED: &str = "… 差异较长，此处仅显示前 512 KiB。";
pub type GitResult<T> = Result<T, Box<dyn Error>>;

#[derive(Default)]
#[repr(C)]
pub struct DiffCounts {
    pub added: usize,
    pub removed: usize,
    pub hunks: usize,
    pub partial: bool,
}

/// # Safety
/// The input is a borrowed UTF-8 patch, valid for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn nw_diff_counts(data: *const u8, len: usize) -> DiffCounts {
    if data.is_null() || len > 8 * DIFF_LIMIT {
        return DiffCounts::default();
    }
    diff_counts(unsafe { std::slice::from_raw_parts(data, len) })
}

/// Count only patch lines inside hunks, excluding file headers.
pub fn diff_counts(bytes: &[u8]) -> DiffCounts {
    let mut counts = DiffCounts::default();
    let mut in_hunk = false;
    for line in bytes.split(|&b| b == b'\n') {
        if line.starts_with(b"diff --git ") {
            in_hunk = false;
        } else if line.starts_with(b"@@ ") {
            in_hunk = true;
            counts.hunks += 1;
        } else if in_hunk && line.starts_with(b"+") {
            counts.added += 1;
        } else if in_hunk && line.starts_with(b"-") {
            counts.removed += 1;
        } else if line == TRUNCATED.as_bytes() {
            counts.partial = true;
        }
    }
    counts
}

#[test]
fn diff_counts_separate_headers_from_content_and_report_truncation() {
    let patch = format!("--- a/x\n+++ b/x\n@@ -1 +1 @@\n--- old\n+++ new\ndiff --git a/z b/z\n--- a/z\n+++ b/z\n{TRUNCATED}");
    let counts = diff_counts(patch.as_bytes());
    assert_eq!((counts.added, counts.removed, counts.hunks), (1, 1, 1));
    assert!(counts.partial);
}

fn append_field(output: &mut Vec<u8>, field: &[u8]) {
    output.extend_from_slice(field.len().to_string().as_bytes());
    output.push(b':');
    output.extend_from_slice(field);
}

#[cfg(test)]
fn length_prefixed_fields(input: &[u8]) -> GitResult<Vec<Vec<u8>>> {
    let mut fields = Vec::new();
    let mut offset = 0;
    while offset < input.len() {
        let colon = input[offset..]
            .iter()
            .position(|byte| *byte == b':')
            .ok_or("长度前缀无效。")?
            + offset;
        if colon == offset
            || colon - offset > 10
            || !input[offset..colon].iter().all(u8::is_ascii_digit)
        {
            return Err("长度前缀无效。".into());
        }
        let size = std::str::from_utf8(&input[offset..colon])?.parse::<usize>()?;
        let start = colon + 1;
        let end = start
            .checked_add(size)
            .filter(|end| *end <= input.len())
            .ok_or("长度前缀超出范围。")?;
        fields.push(input[start..end].to_vec());
        offset = end;
    }
    Ok(fields)
}

pub(crate) fn command(project: &Path) -> Command {
    let mut cmd = Command::new("/usr/bin/git");
    cmd.current_dir(project)
        .args([
            "--no-optional-locks",
            "--no-pager",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.quotePath=false",
            "-c",
            "core.bigFileThreshold=8m",
            "-c",
            "color.ui=false",
        ])
        .env("LC_ALL", "C")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_PREFIX")
        .env_remove("GIT_NAMESPACE")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_CONFIG_COUNT")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    cmd
}

fn validate_absolute_directory(path: &Path, label: &str) -> GitResult<()> {
    if !path.is_absolute()
        || path.as_os_str().as_bytes().len() > 4096
        || path.as_os_str().is_empty()
    {
        return Err(format!("{label} must be an absolute path of at most 4096 bytes").into());
    }
    if path.as_os_str().as_bytes().contains(&0) {
        return Err(format!("{label} contains an invalid NUL byte").into());
    }
    Ok(())
}

fn registered_worktree_roots(project: &Path) -> GitResult<Vec<std::path::PathBuf>> {
    let mut cmd = command(project);
    cmd.args(["worktree", "list", "--porcelain", "-z"]);
    let output = run(&mut cmd, STATUS_LIMIT, false, false)?;
    Ok(output
        .split(|byte| *byte == 0)
        .filter_map(|field| field.strip_prefix(b"worktree "))
        .filter_map(|field| std::str::from_utf8(field).ok())
        .map(std::path::PathBuf::from)
        .collect())
}

/// Create a detached Git worktree for a collaboration task.
///
/// The destination is validated before invoking Git and the command receives
/// each path and revision as an independent argument.  Existing directories
/// and unregistered repositories are rejected so a failed request cannot
/// silently overwrite a user's checkout.
pub fn create_worktree(
    project: &Path,
    destination: &Path,
    revision: Option<&str>,
) -> GitResult<std::path::PathBuf> {
    let project = project.canonicalize()?;
    if !project.is_dir() {
        return Err("project must be a directory".into());
    }
    validate_absolute_directory(destination, "worktree destination")?;
    if destination.exists() {
        return Err("worktree destination already exists".into());
    }
    let parent = destination
        .parent()
        .ok_or("worktree destination has no parent")?;
    fs::create_dir_all(parent)?;
    let parent = parent.canonicalize()?;
    let destination = parent.join(
        destination
            .file_name()
            .ok_or("worktree destination has no final component")?,
    );
    if destination.exists() {
        return Err("worktree destination already exists".into());
    }
    let revision = if let Some(revision) = revision {
        resolve_commit(&project, revision)?
    } else {
        let mut head = command(&project);
        head.args(["rev-parse", "--verify", "HEAD"]);
        String::from_utf8(run(&mut head, 128, false, false)?)?
            .trim()
            .to_owned()
    };
    let mut cmd = command(&project);
    cmd.args(["worktree", "add", "--detach"])
        .arg(&destination)
        .arg(&revision);
    run(&mut cmd, 16 * 1024, false, false)?;
    Ok(destination)
}

/// Remove a registered collaboration worktree.  The main repository and
/// ordinary directories are rejected before Git receives the path.
pub fn remove_worktree(project: &Path, destination: &Path, force: bool) -> GitResult<()> {
    let project = project.canonicalize()?;
    validate_absolute_directory(destination, "worktree destination")?;
    let destination = destination.canonicalize()?;
    if destination == project {
        return Err("cannot remove the main repository as a worktree".into());
    }
    let registered = registered_worktree_roots(&project)?;
    if !registered
        .iter()
        .filter_map(|root| root.canonicalize().ok())
        .any(|root| root == destination)
    {
        return Err("destination is not a registered worktree of this repository".into());
    }
    let mut cmd = command(&project);
    if force {
        cmd.args(["worktree", "remove", "--force"]);
    } else {
        cmd.args(["worktree", "remove"]);
    }
    cmd.arg("--").arg(&destination);
    run(&mut cmd, 16 * 1024, false, false)?;
    Ok(())
}

/// Return registered worktree roots after canonicalizing existing paths.
pub fn worktrees(project: &Path) -> GitResult<Vec<std::path::PathBuf>> {
    let project = project.canonicalize()?;
    registered_worktree_roots(&project)
}

pub fn is_registered_worktree(project: &Path, candidate: &Path) -> GitResult<bool> {
    let project = project.canonicalize()?;
    let candidate = candidate.canonicalize()?;
    if candidate == project || !candidate.is_dir() {
        return Ok(false);
    }
    Ok(registered_worktree_roots(&project)?
        .iter()
        .filter_map(|root| root.canonicalize().ok())
        .any(|root| root == candidate))
}

fn resolve_commit(project: &Path, revision: &str) -> GitResult<String> {
    resolve_commit_with_cancel(project, revision, &|| false)
}
fn resolve_commit_with_cancel(
    project: &Path,
    revision: &str,
    cancel: &dyn Fn() -> bool,
) -> GitResult<String> {
    // Accept a bounded first-parent suffix (including the UI default HEAD~1).
    // Do not pass arbitrary rev-parse expressions from the comparison field.
    let base = if let Some((base, depth)) = revision.split_once('~') {
        if depth.is_empty() || depth.len() > 5 || !depth.bytes().all(|b| b.is_ascii_digit()) {
            return Err("提交或分支名称无效。".into());
        }
        base
    } else {
        revision
    };
    if base.is_empty()
        || revision.len() > 128
        || revision.starts_with('-')
        || revision.contains("..")
        || base
            .bytes()
            .any(|b| !(b.is_ascii_alphanumeric() || b"._/-".contains(&b)))
    {
        return Err("提交或分支名称无效。".into());
    }
    let mut cmd = command(project);
    cmd.args(["rev-parse", "--verify", "--end-of-options"])
        .arg(format!("{revision}^{{commit}}"));
    let resolved = String::from_utf8(read_git(&mut cmd, 256, cancel)?)?
        .trim()
        .to_owned();
    if !(resolved.len() == 40 || resolved.len() == 64)
        || !resolved.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("找不到指定的提交或分支。".into());
    }
    Ok(resolved)
}

// Poll both streams on the calling worker. A ready pipe wakes poll immediately,
// so short-lived Git processes need neither a reader thread nor a sleep per call.
pub(crate) fn read_git(
    cmd: &mut Command,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> GitResult<Vec<u8>> {
    capture(cmd, limit, false, false, Some(cancelled))
}

fn run(cmd: &mut Command, limit: usize, diff: bool, no_index: bool) -> GitResult<Vec<u8>> {
    capture(cmd, limit, diff, no_index, None)
}

fn capture(
    cmd: &mut Command,
    limit: usize,
    diff: bool,
    no_index: bool,
    cancelled: Option<&dyn Fn() -> bool>,
) -> GitResult<Vec<u8>> {
    capture_input(cmd, None, limit, diff, no_index, cancelled)
}

fn capture_input(
    cmd: &mut Command,
    input: Option<&[u8]>,
    limit: usize,
    diff: bool,
    accept_one: bool,
    cancelled: Option<&dyn Fn() -> bool>,
) -> GitResult<Vec<u8>> {
    let crate::process::Output {
        stdout: mut output,
        stderr,
        status,
    } = crate::process::capture(cmd, input, limit, diff, cancelled, Duration::from_secs(30))?;
    let Some(exit) = status else {
        output.extend_from_slice(format!("\n{TRUNCATED}\n").as_bytes());
        return Ok(output);
    };
    if !(exit.success() || accept_one && exit.code() == Some(1)) {
        let message = String::from_utf8_lossy(&stderr);
        if message.contains("not a git repository")
            || message.contains("must be run in a work tree")
        {
            return Err("此目录不在 Git 工作区中。".into());
        }
        return Err(format!("读取 Git 变更失败。{}", message.trim()).into());
    }
    Ok(output)
}

/// Check one batch without interpreting leading ':' or '-' as Git syntax.
/// check-ignore does not support Git's literal pathspec magic. Prefix each
/// validated relative path with "./" and preserve raw bytes in both directions.
pub fn ignored_paths<'a>(
    project: &Path,
    paths: impl IntoIterator<Item = &'a Path>,
    cancel: &dyn Fn() -> bool,
) -> GitResult<std::collections::HashSet<std::path::PathBuf>> {
    let mut input = Vec::new();
    for path in paths {
        if cancel() {
            return Err("已取消".into());
        }
        let bytes = path.as_os_str().as_bytes();
        if bytes.len() > 8192
            || bytes.contains(&0)
            || bytes
                .split(|&b| b == b'/')
                .any(|s| matches!(s, b"" | b"." | b".."))
        {
            return Err("请选择项目内的相对文件路径。".into());
        }
        if input.len() + bytes.len() + 3 > STATUS_LIMIT {
            return Err("文件路径总长度超过上限。".into());
        }
        input.extend_from_slice(b"./");
        input.extend_from_slice(bytes);
        input.push(0);
    }
    if input.is_empty() {
        return Ok(Default::default());
    }
    let mut cmd = command(project);
    cmd.args([
        "--no-literal-pathspecs",
        "check-ignore",
        "--no-index",
        "--stdin",
        "-z",
    ]);
    let output = match capture_input(
        &mut cmd,
        Some(&input),
        STATUS_LIMIT,
        false,
        true,
        Some(cancel),
    ) {
        Ok(out) => out,
        Err(e) if e.to_string() == "此目录不在 Git 工作区中。" => {
            return Ok(Default::default())
        }
        Err(e) => return Err(e),
    };
    Ok(output
        .split(|&byte| byte == 0)
        .filter(|s| !s.is_empty())
        .map(|s| std::ffi::OsStr::from_bytes(s.strip_prefix(b"./").unwrap_or(s)).into())
        .collect())
}

/// Return one NUL-delimited commit/author/timestamp/subject record per source line.
/// Git metadata cannot contain NUL, so the compact protocol is unambiguous.
pub fn blame(project: &Path, path: &Path) -> GitResult<Vec<u8>> {
    blame_cancellable(project, path, &|| false)
}
pub fn blame_cancellable(
    project: &Path,
    path: &Path,
    cancel: &dyn Fn() -> bool,
) -> GitResult<Vec<u8>> {
    validate_path(project, path)?;
    let mut cmd = command(project);
    cmd.args(["blame", "--line-porcelain", "--"]);
    cmd.arg(path);
    let output = read_git(&mut cmd, BLAME_LIMIT, cancel)?;
    let mut result = Vec::new();
    let (mut hash, mut author, mut timestamp, mut summary) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for row in output.split(|&b| b == b'\n') {
        let first = row.split(|&b| b == b' ').next().unwrap_or_default();
        if matches!(first.len(), 40 | 64) && first.iter().all(u8::is_ascii_hexdigit) {
            hash = first.to_vec();
        } else if let Some(value) = row.strip_prefix(b"author ") {
            author = value.to_vec();
        } else if let Some(value) = row.strip_prefix(b"author-time ") {
            timestamp = value.to_vec();
        } else if let Some(value) = row.strip_prefix(b"summary ") {
            summary = value.to_vec();
        } else if row.first() == Some(&b'\t') {
            result.extend_from_slice(&hash);
            result.push(0);
            result.extend_from_slice(&author);
            result.push(0);
            result.extend_from_slice(&timestamp);
            result.push(0);
            result.extend_from_slice(&summary);
            result.push(0);
        }
    }
    Ok(result)
}

pub fn history(project: &Path, path: &Path) -> GitResult<Vec<u8>> {
    history_cancellable(project, path, &|| false)
}
pub fn history_cancellable(
    project: &Path,
    path: &Path,
    cancel: &dyn Fn() -> bool,
) -> GitResult<Vec<u8>> {
    validate_path(project, path)?;
    let mut cmd = command(project);
    cmd.args([
        "log",
        "-z",
        "-n",
        "200",
        "--format=%H%x00%an%x00%at%x00%s",
        "--follow",
        "--",
    ])
    .arg(path);
    let raw = read_git(&mut cmd, HISTORY_LIMIT, cancel)?;
    // git log -z terminates each record with NUL. Unlike an ASCII record
    // separator, it cannot occur inside a subject. Preserve empty decorations.
    let mut result = Vec::new();
    if let Some(fields) = raw.strip_suffix(&[0]) {
        for field in fields.split(|&byte| byte == 0) {
            append_field(&mut result, field);
        }
    } else if !raw.is_empty() {
        return Err("提交历史记录不完整。".into());
    }
    Ok(result)
}

pub fn graph(project: &Path) -> GitResult<Vec<u8>> {
    graph_cancellable(project, &|| false)
}
pub fn graph_cancellable(project: &Path, cancel: &dyn Fn() -> bool) -> GitResult<Vec<u8>> {
    let mut cmd = command(project);
    cmd.args([
        "log",
        "-z",
        "--all",
        "--topo-order",
        "-n",
        "300",
        "--format=%H%x00%P%x00%an%x00%at%x00%s%x00%D",
    ]);
    let raw = read_git(&mut cmd, HISTORY_LIMIT, cancel)?;
    // git log -z terminates each record with NUL. Unlike an ASCII record
    // separator, it cannot occur inside a subject. Preserve empty decorations.
    let mut result = Vec::new();
    if let Some(fields) = raw.strip_suffix(&[0]) {
        for field in fields.split(|&byte| byte == 0) {
            append_field(&mut result, field);
        }
    } else if !raw.is_empty() {
        return Err("提交历史记录不完整。".into());
    }
    Ok(result)
}

pub fn snapshot(project: &Path, revision: &str, path: &Path) -> GitResult<Vec<u8>> {
    snapshot_cancellable(project, revision, path, &|| false)
}
pub fn snapshot_cancellable(
    project: &Path,
    revision: &str,
    path: &Path,
    cancel: &dyn Fn() -> bool,
) -> GitResult<Vec<u8>> {
    let revision = resolve_commit_with_cancel(project, revision, cancel)?;
    validate_path(project, path)?;
    let mut cmd = command(project);
    cmd.args(["show", "--no-ext-diff", "--no-textconv"])
        .arg(format!("{revision}:{}", path.display()));
    capture(&mut cmd, DIFF_LIMIT, true, false, Some(cancel))
}

pub fn changed_files(project: &Path, revision: &str) -> GitResult<Vec<u8>> {
    changed_files_cancellable(project, revision, &|| false)
}
pub fn changed_files_cancellable(
    project: &Path,
    revision: &str,
    cancel: &dyn Fn() -> bool,
) -> GitResult<Vec<u8>> {
    let revision = resolve_commit_with_cancel(project, revision, cancel)?;
    let mut cmd = command(project);
    cmd.args([
        "diff-tree",
        "--root",
        "--no-commit-id",
        "--name-status",
        "--no-renames",
        "--diff-merges=first-parent",
        "-r",
        "-z",
        &revision,
    ]);
    read_git(&mut cmd, STATUS_LIMIT, cancel)
}

pub fn commit_diff(project: &Path, revision: &str, path: Option<&Path>) -> GitResult<Vec<u8>> {
    commit_diff_cancellable(project, revision, path, &|| false)
}
pub fn commit_diff_cancellable(
    project: &Path,
    revision: &str,
    path: Option<&Path>,
    cancel: &dyn Fn() -> bool,
) -> GitResult<Vec<u8>> {
    let revision = resolve_commit_with_cancel(project, revision, cancel)?;
    if let Some(path) = path {
        validate_path(project, path)?;
    }
    let mut cmd = command(project);
    cmd.args([
        "show",
        "--format=fuller",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--submodule=short",
        &revision,
        "--",
    ]);
    if let Some(path) = path {
        cmd.arg(path);
    }
    capture(&mut cmd, DIFF_LIMIT, true, false, Some(cancel))
}

pub fn compare(project: &Path, base: &str, head: &str, path: Option<&Path>) -> GitResult<Vec<u8>> {
    compare_cancellable(project, base, head, path, &|| false)
}
pub fn compare_cancellable(
    project: &Path,
    base: &str,
    head: &str,
    path: Option<&Path>,
    cancel: &dyn Fn() -> bool,
) -> GitResult<Vec<u8>> {
    let base = resolve_commit_with_cancel(project, base, cancel)?;
    let head = resolve_commit_with_cancel(project, head, cancel)?;
    if let Some(path) = path {
        validate_path(project, path)?;
    }
    let mut cmd = command(project);
    cmd.args([
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--submodule=short",
        &base,
        &head,
        "--",
    ]);
    if let Some(path) = path {
        cmd.arg(path);
    }
    capture(&mut cmd, DIFF_LIMIT, true, false, Some(cancel))
}

fn status_entries(project: &Path, path: &Path, cancel: &dyn Fn() -> bool) -> GitResult<Vec<u8>> {
    let mut cmd = command(project);
    cmd.args([
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--no-renames",
        "--",
    ])
    .arg(path);
    read_git(&mut cmd, STATUS_LIMIT, cancel)
}

fn prefix(project: &Path) -> GitResult<Vec<u8>> {
    let mut cmd = command(project);
    cmd.args(["rev-parse", "--show-prefix"]);
    let mut bytes = run(&mut cmd, 16 * 1024, false, false)?;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    Ok(bytes)
}

/// Only enter an actual nested worktree, never an ordinary directory in its parent repository.
pub fn nested_repository(project: &Path, path: &Path) -> GitResult<Vec<u8>> {
    validate_path(project, path)?;
    let target = project.join(path);
    let metadata = fs::symlink_metadata(&target)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("请选择嵌套 Git 仓库目录。".into());
    }
    if !target.join(".git").exists() {
        return Err("此目录不是独立 Git 仓库。".into());
    }
    let resolved = target.canonicalize()?;
    let root = project.canonicalize()?;
    if !resolved.starts_with(&root) || resolved == root {
        return Err("仓库必须位于当前目录内。".into());
    }
    let mut cmd = command(&resolved);
    cmd.args(["rev-parse", "--show-prefix"]);
    if !run(&mut cmd, 8192, false, false)?
        .iter()
        .all(u8::is_ascii_whitespace)
    {
        return Err("此目录不是独立 Git 仓库根目录。".into());
    }
    Ok(resolved.as_os_str().as_bytes().to_vec())
}

pub fn status(project: &Path) -> GitResult<Vec<u8>> {
    relative_status(project, &prefix(project)?, &|| false)
}

fn relative_status(project: &Path, prefix: &[u8], cancel: &dyn Fn() -> bool) -> GitResult<Vec<u8>> {
    // Porcelain v1 reports repository-relative paths, including in subdirectories.
    let entries = status_entries(project, Path::new("."), cancel)?;
    if prefix.is_empty() {
        return Ok(entries);
    }
    let mut result = Vec::with_capacity(entries.len());
    for entry in entries.split(|b| *b == 0).filter(|entry| entry.len() > 3) {
        if let Some(rel) = entry[3..].strip_prefix(prefix) {
            result.extend_from_slice(&entry[..3]);
            result.extend_from_slice(rel);
            result.push(0);
        }
    }
    Ok(result)
}

fn status_rows(entries: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    entries
        .split(|&b| b == 0)
        .filter(|entry| entry.len() > 3)
        .map(|entry| (&entry[..2], &entry[3..]))
}

fn status_and_numstat(project: &Path, cancel: &dyn Fn() -> bool) -> GitResult<(Vec<u8>, Vec<u8>)> {
    // --revs-only omits an unborn HEAD. A nonempty prefix ends in '/', so
    // only the last line can be an object id even if the prefix contains LF.
    let mut cmd = command(project);
    cmd.args(["rev-parse", "--show-prefix", "--revs-only", "HEAD"]);
    let raw = read_git(&mut cmd, 16 * 1024, cancel)?;
    let raw = raw.strip_suffix(b"\n").unwrap_or(&raw);
    let (prefix, head) = match raw.iter().rposition(|&b| b == b'\n') {
        Some(i)
            if matches!(raw.len() - i - 1, 40 | 64)
                && raw[i + 1..].iter().all(u8::is_ascii_hexdigit) =>
        {
            (&raw[..i], Some(std::str::from_utf8(&raw[i + 1..])?))
        }
        _ => (raw, None),
    };
    let entries = relative_status(project, prefix, cancel)?;
    if !status_rows(&entries).any(|(state, _)| state != b"??") {
        return Ok((entries, Vec::new()));
    }
    // hash-object without -w writes nothing and respects the repo's hash format.
    let empty_tree;
    let base = if let Some(id) = head {
        id
    } else {
        let mut empty = command(project);
        empty.args(["hash-object", "-t", "tree", "--stdin"]);
        empty_tree = read_git(&mut empty, 128, cancel)?;
        std::str::from_utf8(&empty_tree)?.trim()
    };
    let mut cmd = command(project);
    cmd.args([
        "diff",
        "--numstat",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--relative",
        base,
        "--",
        ".",
    ]);
    Ok((entries, read_git(&mut cmd, STATUS_LIMIT, cancel)?))
}

type Counts = (Option<u64>, Option<u64>);

// --no-renames -z gives one NUL-terminated record per file, with two
// leading tab-separated numbers. Path bytes may include tabs and newlines.
fn numstat_rows(input: &[u8]) -> impl Iterator<Item = GitResult<(&[u8], Counts)>> {
    input
        .split(|&b| b == 0)
        .filter(|row| !row.is_empty())
        .map(|row| {
            let mut fields = row.splitn(3, |&b| b == b'\t');
            let mut number = || -> GitResult<Option<u64>> {
                let field = fields.next().ok_or("Git 返回了无效的 numstat 记录")?;
                if field == b"-" {
                    Ok(None)
                } else {
                    Ok(Some(std::str::from_utf8(field)?.parse()?))
                }
            };
            let counts = (number()?, number()?);
            let path = fields
                .next()
                .filter(|p| !p.is_empty())
                .ok_or("Git 返回了无效的 numstat 路径")?;
            Ok((path, counts))
        })
}

/// Byte paths are kept intact even when filenames contain newlines or invalid UTF-8.
pub struct Change {
    pub state: [u8; 2],
    pub path: std::path::PathBuf,
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

pub fn changes(project: &Path, cancel: &dyn Fn() -> bool) -> GitResult<Vec<Change>> {
    let (entries, numbers) = status_and_numstat(project, cancel)?;
    let counts = numstat_rows(&numbers).collect::<GitResult<std::collections::HashMap<_, _>>>()?;
    let mut rows = Vec::new();
    let mut buffer = [0u8; 32 * 1024];
    for (state, path) in status_rows(&entries) {
        if cancel() {
            return Err("已取消".into());
        }
        let (additions, deletions) = if state == b"??" {
            untracked_line_counts(project, path, &mut buffer).unwrap_or((None, None))
        } else {
            counts.get(path).copied().unwrap_or((None, None))
        };
        rows.push(Change {
            state: [state[0], state[1]],
            path: std::ffi::OsStr::from_bytes(path).into(),
            additions,
            deletions,
        });
    }
    Ok(rows)
}

/// Return status, relative path, additions, and deletions as length-prefixed fields.
/// A dash marks a binary or oversized file whose line totals are unavailable.
pub fn status_with_stats(project: &Path) -> GitResult<Vec<u8>> {
    let mut output = Vec::new();
    for row in changes(project, &|| false)? {
        append_field(&mut output, &row.state);
        append_field(&mut output, row.path.as_os_str().as_bytes());
        for count in [row.additions, row.deletions] {
            match count {
                Some(value) => append_field(&mut output, value.to_string().as_bytes()),
                None => append_field(&mut output, b"-"),
            }
        }
    }
    Ok(output)
}

fn untracked_line_counts(project: &Path, path: &[u8], buffer: &mut [u8]) -> Option<Counts> {
    let relative = Path::new(std::ffi::OsStr::from_bytes(path));
    validate_path(project, relative).ok()?;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(project.join(relative))
        .ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > FILE_LIMIT {
        return None;
    }
    let mut input = file.take(FILE_LIMIT + 1);
    let mut lines = 0;
    let mut partial = false;
    loop {
        let len = input.read(buffer).ok()?;
        if len == 0 {
            break;
        }
        let chunk = &buffer[..len];
        if input.limit() == 0 || chunk.contains(&0) {
            return None;
        }
        lines += chunk.iter().filter(|&&byte| byte == b'\n').count() as u64;
        partial = chunk.last() != Some(&b'\n');
    }
    Some((Some(lines + u64::from(partial)), Some(0)))
}

// Untracked paths count towards the file count but not tracked line totals.
pub fn summary(project: &Path) -> GitResult<Vec<u8>> {
    let (count, additions, deletions) = change_summary(project, &|| false)?;
    Ok(format!("{count} {additions} {deletions}").into_bytes())
}

pub fn change_summary(project: &Path, cancel: &dyn Fn() -> bool) -> GitResult<(usize, u64, u64)> {
    let (entries, numbers) = status_and_numstat(project, cancel)?;
    let count = status_rows(&entries).count();
    let (mut additions, mut deletions) = (0u64, 0u64);
    for result in numstat_rows(&numbers) {
        let (_, (added, deleted)) = result?;
        additions += added.unwrap_or(0);
        deletions += deleted.unwrap_or(0);
    }
    Ok((count, additions, deletions))
}

fn validate_path(project: &Path, path: &Path) -> GitResult<()> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err("请选择项目内的相对文件路径。".into());
    }
    let mut at = project.to_path_buf();
    let mut components = path.components().peekable();
    while let Some(component) = components.next() {
        at.push(component);
        if components.peek().is_some() {
            match fs::symlink_metadata(&at) {
                Ok(m) if m.file_type().is_symlink() => {
                    return Err("无法预览符号链接目录内的文件。".into())
                }
                Ok(_) => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                Err(e) => return Err(e.into()),
            }
        }
    }
    Ok(())
}

fn patch(project: &Path, path: &Path, staged: bool, untracked: bool) -> GitResult<Vec<u8>> {
    let mut cmd = command(project);
    cmd.args([
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--submodule=short",
        "--relative",
    ]);
    if staged {
        cmd.arg("--cached");
    }
    if untracked {
        cmd.args(["--no-index", "--", "/dev/null"]);
    } else {
        cmd.arg("--");
    }
    cmd.arg(path);
    run(&mut cmd, DIFF_LIMIT, true, untracked)
}

fn section(output: &mut Vec<u8>, title: &str, patch: &[u8]) {
    if !output.is_empty() {
        output.push(b'\n');
    }
    output.extend_from_slice(title.as_bytes());
    output.push(b'\n');
    output.extend_from_slice(patch);
    if !output.ends_with(b"\n") {
        output.push(b'\n');
    }
}

pub fn diff(project: &Path, path: &Path) -> GitResult<Vec<u8>> {
    validate_path(project, path)?;
    let mut repo_path = prefix(project)?;
    // Components remove trailing separators and internal "." while preserving filename bytes.
    let clean_path: std::path::PathBuf = path.components().collect();
    repo_path.extend_from_slice(clean_path.as_os_str().as_bytes());
    let entries = status_entries(project, &clean_path, &|| false)?;
    let mut staged = false;
    let mut unstaged = false;
    let mut untracked = false;
    for entry in entries
        .split(|b| *b == 0)
        .filter(|e| e.get(3..) == Some(repo_path.as_slice()))
    {
        if &entry[..2] == b"??" {
            untracked = true;
        } else {
            staged |= entry[0] != b' ';
            unstaged |= entry[1] != b' ';
        }
    }
    if !(staged || unstaged || untracked) {
        return Ok("此文件目前没有 Git 差异。\n".as_bytes().to_vec());
    }
    let mut result = Vec::new();
    if staged {
        section(
            &mut result,
            "已暂存",
            &patch(project, &clean_path, true, false)?,
        );
    }
    if unstaged || untracked {
        let metadata = match fs::symlink_metadata(project.join(&clean_path)) {
            Ok(metadata) => Some(metadata),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let title = if untracked { "未跟踪" } else { "未暂存" };
        let preview = match metadata {
            Some(m) if !(m.is_file() || m.file_type().is_symlink()) => {
                "此项目不是普通文件，无法逐行预览。\n".as_bytes().to_vec()
            }
            Some(m) if m.len() > FILE_LIMIT => {
                "文件超过 8 MiB，已省略内容预览。\n".as_bytes().to_vec()
            }
            _ => patch(project, &clean_path, false, untracked)?,
        };
        section(&mut result, title, &preview);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "nullwave-git-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn git(&self, args: &[&str]) -> String {
            let output = Command::new("/usr/bin/git")
                .arg("-C")
                .arg(&self.0)
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        }
        fn commit(&self, message: &str) -> String {
            self.git(&["add", "--", "."]);
            self.git(&["commit", "-m", message, "--quiet"]);
            self.git(&["rev-parse", "HEAD"])
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn nested_worktrees_require_a_safe_repository_root() {
        let outer = Fixture::new();
        outer.git(&["init", "--quiet"]);
        let nested = outer.0.join("nested");
        fs::create_dir(&nested).unwrap();
        assert!(nested_repository(&outer.0, Path::new("nested")).is_err());
        let result = Command::new("/usr/bin/git")
            .arg("init")
            .arg("--quiet")
            .arg(&nested)
            .status()
            .unwrap();
        assert!(result.success());
        assert_eq!(
            nested_repository(&outer.0, Path::new("nested")).unwrap(),
            nested.canonicalize().unwrap().as_os_str().as_bytes()
        );
        assert!(nested_repository(&outer.0, Path::new("../escape")).is_err());
        std::os::unix::fs::symlink(&nested, outer.0.join("linked")).unwrap();
        assert!(nested_repository(&outer.0, Path::new("linked")).is_err());
    }

    #[test]
    fn managed_worktree_create_and_cleanup_are_scoped_to_the_repository() {
        let repository = Fixture::new();
        repository.git(&["init", "--quiet"]);
        repository.git(&["config", "user.name", "Worktree Test"]);
        repository.git(&["config", "user.email", "worktree@example.invalid"]);
        fs::write(repository.0.join("README.md"), "baseline\n").unwrap();
        let revision = repository.commit("baseline");
        let parent = std::env::temp_dir().join(format!(
            "nullwave-managed-worktree-{}-{}",
            std::process::id(),
            revision
        ));
        let destination = parent.join("checkout");
        let created = create_worktree(&repository.0, &destination, Some(&revision)).unwrap();
        assert_eq!(created, destination.canonicalize().unwrap());
        assert_eq!(worktrees(&repository.0).unwrap().len(), 2);
        assert!(create_worktree(&repository.0, &destination, Some(&revision)).is_err());

        fs::write(destination.join("user-change.txt"), "keep this change\n").unwrap();
        assert!(remove_worktree(&repository.0, &destination, false).is_err());
        assert!(destination.join("user-change.txt").exists());
        fs::remove_file(destination.join("user-change.txt")).unwrap();
        remove_worktree(&repository.0, &destination, false).unwrap();
        assert!(!destination.exists());
        assert_eq!(worktrees(&repository.0).unwrap().len(), 1);
        let _ = fs::remove_dir_all(parent);
    }

    #[test]
    fn history_graph_commit_files_snapshot_and_compare_share_safe_refs() {
        let repo = Fixture::new();
        repo.git(&["init", "--quiet"]);
        repo.git(&["config", "user.name", "GitLens Test"]);
        repo.git(&["config", "user.email", "gitlens@example.invalid"]);
        fs::write(repo.0.join("file.txt"), "before\n").unwrap();
        let first = repo.commit("initial");
        fs::write(repo.0.join("file.txt"), "before\nafter\n").unwrap();
        let second = repo.commit("update");

        let graph = graph(&repo.0).unwrap();
        let graph_fields = length_prefixed_fields(&graph).unwrap();
        assert_eq!(
            graph_fields.len(),
            12,
            "{:?}",
            graph_fields
                .iter()
                .map(|f| String::from_utf8_lossy(f))
                .collect::<Vec<_>>()
        );

        let history = history(&repo.0, Path::new("file.txt")).unwrap();
        assert_eq!(length_prefixed_fields(&history).unwrap().len(), 8);

        let files = changed_files(&repo.0, &second).unwrap();
        assert_eq!(
            files
                .split(|byte| *byte == 0)
                .filter(|field| !field.is_empty())
                .count(),
            2
        );
        assert_eq!(
            snapshot(&repo.0, &first, Path::new("file.txt")).unwrap(),
            b"before\n"
        );
        assert!(String::from_utf8(
            commit_diff(&repo.0, &second, Some(Path::new("file.txt"))).unwrap()
        )
        .unwrap()
        .contains("+after"));
        assert!(
            String::from_utf8(compare(&repo.0, &first, &second, None).unwrap())
                .unwrap()
                .contains("+after")
        );
        assert_eq!(resolve_commit(&repo.0, "HEAD~1").unwrap(), first);
        assert!(resolve_commit(&repo.0, "HEAD~1~2").is_err());
        assert!(resolve_commit(&repo.0, "~1").is_err());
        assert!(graph_cancellable(&repo.0, &|| true).is_err());
        assert!(compare_cancellable(&repo.0, &first, "HEAD", None, &|| true).is_err());
        assert!(resolve_commit(&repo.0, "--help").is_err());
        assert!(validate_path(&repo.0, Path::new("../escape")).is_err());
    }

    #[test]
    fn status_scopes_unborn_and_committed_changes_to_a_subdirectory() {
        let repo = Fixture::new();
        repo.git(&["init", "--quiet"]);
        repo.git(&["config", "user.name", "Status Test"]);
        repo.git(&["config", "user.email", "status@example.invalid"]);
        let dir = repo.0.join("prefix\nwith-tab\t");
        fs::create_dir(&dir).unwrap();
        fs::write(repo.0.join("outside"), "outside\n").unwrap();
        fs::write(dir.join("staged"), "a\nb\n").unwrap();
        assert_eq!(summary(&dir).unwrap(), b"1 0 0");
        repo.git(&["add", "."]);
        assert_eq!(summary(&dir).unwrap(), b"1 2 0");
        assert_eq!(summary(&repo.0).unwrap(), b"2 3 0");
        repo.commit("initial");
        assert_eq!(summary(&repo.0).unwrap(), b"0 0 0");
        fs::write(dir.join("staged"), "a\n").unwrap();
        fs::write(dir.join("untracked"), format!("{}\nend", "x".repeat(32767))).unwrap();
        fs::write(repo.0.join("outside"), "outside\nchange\n").unwrap();
        assert_eq!(summary(&dir).unwrap(), b"2 0 1");
        assert_eq!(summary(&repo.0).unwrap(), b"3 1 1");
        let rows = length_prefixed_fields(&status_with_stats(&dir).unwrap()).unwrap();
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[1], b"staged");
        assert_eq!(rows[3], b"1");
        assert_eq!(rows[5], b"untracked");
        assert_eq!(rows[6], b"2");
    }

    #[test]
    fn ignored_paths_supports_raw_names_and_cancellation() {
        let repo = Fixture::new();
        let paths = ["space dir", ":x.log", "a\nb.log", "keep.txt", "-n.log"].map(Path::new);
        assert!(ignored_paths(&repo.0, paths, &|| false).unwrap().is_empty());
        repo.git(&["init", "--quiet"]);
        fs::create_dir(repo.0.join("space dir")).unwrap();
        fs::write(repo.0.join(".gitignore"), "space dir/\n*.log\n").unwrap();
        let ignored = ignored_paths(&repo.0, paths, &|| false).unwrap();
        for p in paths {
            assert_eq!(ignored.contains(p), p != Path::new("keep.txt"), "{p:?}");
        }
        assert!(ignored_paths(&repo.0, paths, &|| true).is_err());
        assert!(ignored_paths(&repo.0, [Path::new("../outside")], &|| false).is_err());
        assert!(ignored_paths(&repo.0, [Path::new("keep.txt")], &|| false)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn capture_drains_both_pipes_and_cancels_process_groups() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "printf first; printf error >&2; printf second"]);
        assert_eq!(read_git(&mut cmd, 11, &|| false).unwrap(), b"firstsecond");
        for script in ["exec /usr/bin/yes", "exec /usr/bin/yes >&2"] {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", script]);
            let err = read_git(&mut cmd, 32, &|| false).unwrap_err();
            assert!(err.to_string().contains("超过大小上限"));
        }
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "/bin/sleep 8 & wait"]);
        let start = Instant::now();
        let err = read_git(&mut cmd, 16, &|| {
            start.elapsed() > Duration::from_millis(75)
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "已取消");
        assert!(start.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn status_stats_count_tracked_and_untracked_text_without_corrupting_paths() {
        let repo = Fixture::new();
        repo.git(&["init", "--quiet"]);
        repo.git(&["config", "user.name", "GitLens Test"]);
        repo.git(&["config", "user.email", "gitlens@example.invalid"]);
        fs::write(repo.0.join("tracked.txt"), "before\nremove\n").unwrap();
        repo.commit("initial");
        fs::write(repo.0.join("tracked.txt"), "before\nadd one\nadd two\n").unwrap();

        let odd_name = std::ffi::OsStr::from_bytes(b"odd\tname\n.swift");
        fs::write(repo.0.join(odd_name), "one\ntwo").unwrap();
        fs::write(repo.0.join("binary.dat"), [0, 1, 2]).unwrap();

        let fields = length_prefixed_fields(&status_with_stats(&repo.0).unwrap()).unwrap();
        let rows: std::collections::HashMap<Vec<u8>, Vec<Vec<u8>>> = fields
            .chunks_exact(4)
            .map(|row| (row[1].clone(), row.iter().map(Clone::clone).collect()))
            .collect();

        let tracked = &rows[b"tracked.txt".as_slice()];
        assert_eq!(tracked[0], b" M");
        assert_eq!(tracked[2], b"2");
        assert_eq!(tracked[3], b"1");

        let odd = &rows[b"odd\tname\n.swift".as_slice()];
        assert_eq!(odd[0], b"??");
        assert_eq!(odd[2], b"2");
        assert_eq!(odd[3], b"0");

        let binary = &rows[b"binary.dat".as_slice()];
        assert_eq!(binary[2], b"-");
        assert_eq!(binary[3], b"-");
    }
}
