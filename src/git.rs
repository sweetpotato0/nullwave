use std::error::Error;
use std::fs;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path};
use std::process::{Command, Stdio};
use std::thread;

const STATUS_LIMIT: usize = 4 * 1024 * 1024;
const DIFF_LIMIT: usize = 512 * 1024;
const BLAME_LIMIT: usize = 32 * 1024 * 1024;
const HISTORY_LIMIT: usize = 2 * 1024 * 1024;
const FILE_LIMIT: u64 = 8 * 1024 * 1024;
const O_NOFOLLOW: i32 = 0x0100;
pub type GitResult<T> = Result<T, Box<dyn Error>>;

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

fn command(project: &Path) -> Command {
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
    if revision.is_empty()
        || revision.len() > 128
        || revision.starts_with('-')
        || revision.contains("..")
        || revision
            .bytes()
            .any(|b| !(b.is_ascii_alphanumeric() || b"._/-".contains(&b)))
    {
        return Err("提交或分支名称无效。".into());
    }
    let mut cmd = command(project);
    cmd.args(["rev-parse", "--verify", "--end-of-options"])
        .arg(format!("{revision}^{{commit}}"));
    let resolved = String::from_utf8(run(&mut cmd, 256, false, false)?)?
        .trim()
        .to_owned();
    if !(resolved.len() == 40 || resolved.len() == 64)
        || !resolved.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("找不到指定的提交或分支。".into());
    }
    Ok(resolved)
}

// Read both pipes concurrently. Stop Git when a large repository or diff reaches the cap.
fn run(cmd: &mut Command, limit: usize, diff: bool, no_index: bool) -> GitResult<Vec<u8>> {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let stderr = child.stderr.take().unwrap();
    let errors = thread::spawn(move || {
        let mut buffer = Vec::new();
        stderr
            .take(16 * 1024)
            .read_to_end(&mut buffer)
            .map(|_| buffer)
    });
    let mut output = Vec::new();
    let read = child
        .stdout
        .take()
        .unwrap()
        .take(limit as u64 + 1)
        .read_to_end(&mut output);
    let truncated = output.len() > limit;
    if truncated || read.is_err() {
        let _ = child.kill();
    }
    let exit = child.wait()?;
    let stderr = errors
        .join()
        .map_err(|_| io::Error::other("读取 Git 错误信息失败"))??;
    read?;
    if truncated {
        if !diff {
            return Err("Git 输出超过大小上限。".into());
        }
        output.truncate(limit);
        output.extend_from_slice("\n… 差异较长，此处仅显示前 512 KiB。\n".as_bytes());
    } else if !(exit.success() || no_index && exit.code() == Some(1)) {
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

/// Return one NUL-delimited commit/author/timestamp/subject record per source line.
/// Git metadata cannot contain NUL, so the compact protocol is unambiguous.
pub fn blame(project: &Path, path: &Path) -> GitResult<Vec<u8>> {
    validate_path(project, path)?;
    let mut cmd = command(project);
    cmd.args(["blame", "--line-porcelain", "--"]);
    cmd.arg(path);
    let output = run(&mut cmd, BLAME_LIMIT, false, false)?;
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
    validate_path(project, path)?;
    let mut cmd = command(project);
    cmd.args([
        "log",
        "-n",
        "200",
        "--format=%H%x00%an%x00%at%x00%s%x1e",
        "--follow",
        "--",
    ])
    .arg(path);
    let raw = run(&mut cmd, HISTORY_LIMIT, false, false)?;
    let mut result = Vec::new();
    for entry in raw.split(|byte| *byte == 0x1e) {
        let entry = entry.strip_prefix(b"\n").unwrap_or(entry);
        let entry = entry.strip_suffix(b"\n").unwrap_or(entry);
        if entry.is_empty() {
            continue;
        }
        for field in entry.split(|byte| *byte == 0) {
            append_field(&mut result, field);
        }
    }
    Ok(result)
}

pub fn graph(project: &Path) -> GitResult<Vec<u8>> {
    let mut cmd = command(project);
    cmd.args([
        "log",
        "--all",
        "--topo-order",
        "-n",
        "300",
        "--format=%H%x00%P%x00%an%x00%at%x00%s%x00%D%x1e",
    ]);
    let raw = run(&mut cmd, HISTORY_LIMIT, false, false)?;
    let mut result = Vec::new();
    for entry in raw.split(|byte| *byte == 0x1e) {
        let entry = entry.strip_prefix(b"\n").unwrap_or(entry);
        let entry = entry.strip_suffix(b"\n").unwrap_or(entry);
        if entry.is_empty() {
            continue;
        }
        for field in entry.split(|byte| *byte == 0) {
            append_field(&mut result, field);
        }
    }
    Ok(result)
}

pub fn snapshot(project: &Path, revision: &str, path: &Path) -> GitResult<Vec<u8>> {
    let revision = resolve_commit(project, revision)?;
    validate_path(project, path)?;
    let mut cmd = command(project);
    cmd.args(["show", "--no-ext-diff", "--no-textconv"])
        .arg(format!("{revision}:{}", path.display()));
    run(&mut cmd, DIFF_LIMIT, true, false)
}

pub fn changed_files(project: &Path, revision: &str) -> GitResult<Vec<u8>> {
    let revision = resolve_commit(project, revision)?;
    let mut cmd = command(project);
    cmd.args([
        "diff-tree",
        "--root",
        "--no-commit-id",
        "--name-status",
        "-r",
        "-z",
        &revision,
    ]);
    run(&mut cmd, STATUS_LIMIT, false, false)
}

pub fn commit_diff(project: &Path, revision: &str, path: Option<&Path>) -> GitResult<Vec<u8>> {
    let revision = resolve_commit(project, revision)?;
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
    run(&mut cmd, DIFF_LIMIT, true, false)
}

pub fn compare(project: &Path, base: &str, head: &str, path: Option<&Path>) -> GitResult<Vec<u8>> {
    let base = resolve_commit(project, base)?;
    let head = resolve_commit(project, head)?;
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
    run(&mut cmd, DIFF_LIMIT, true, false)
}

fn status_entries(project: &Path, path: &Path) -> GitResult<Vec<u8>> {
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
    run(&mut cmd, STATUS_LIMIT, false, false)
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
    // Porcelain v1 paths are always repository-relative, even when using -C or a pathspec.
    let prefix = prefix(project)?;
    let entries = status_entries(project, Path::new("."))?;
    let mut result = Vec::with_capacity(entries.len());
    for entry in entries.split(|b| *b == 0).filter(|entry| entry.len() > 3) {
        if let Some(rel) = entry[3..].strip_prefix(prefix.as_slice()) {
            result.extend_from_slice(&entry[..3]);
            result.extend_from_slice(rel);
            result.push(0);
        }
    }
    Ok(result)
}

/// Return status, relative path, additions, and deletions as length-prefixed fields.
/// A dash marks a binary or oversized file whose line totals are unavailable.
pub fn status_with_stats(project: &Path) -> GitResult<Vec<u8>> {
    let entries = status(project)?;
    let mut files = Vec::new();
    for entry in entries
        .split(|byte| *byte == 0)
        .filter(|entry| entry.len() > 3)
    {
        let status = entry[..2].to_vec();
        let path = entry[3..].to_vec();
        files.push((status, path));
    }
    if files.is_empty() {
        return Ok(Vec::new());
    }

    let mut head = command(project);
    head.args(["rev-parse", "--verify", "--quiet", "HEAD"]);
    let has_head = head
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?
        .success();
    let base = if has_head {
        "HEAD".to_owned()
    } else {
        let mut empty = command(project);
        empty.args(["hash-object", "-t", "tree", "--stdin"]);
        String::from_utf8(run(&mut empty, 128, false, false)?)?
            .trim()
            .to_owned()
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
        &base,
        "--",
        ".",
    ]);
    let numbers = run(&mut cmd, STATUS_LIMIT, false, false)?;
    let mut counts = std::collections::HashMap::<Vec<u8>, (Option<u64>, Option<u64>)>::new();
    for (path, additions, deletions) in parse_numstat_records(&numbers)? {
        counts.insert(path, (additions, deletions));
    }

    let mut output = Vec::new();
    for (status, path) in files {
        let (additions, deletions) = if status == b"??" {
            untracked_line_counts(project, &path).unwrap_or((None, None))
        } else {
            counts.get(&path).copied().unwrap_or((None, None))
        };
        append_field(&mut output, &status);
        append_field(&mut output, &path);
        append_field(
            &mut output,
            additions
                .map_or_else(|| b"-".to_vec(), |value| value.to_string().into_bytes())
                .as_slice(),
        );
        append_field(
            &mut output,
            deletions
                .map_or_else(|| b"-".to_vec(), |value| value.to_string().into_bytes())
                .as_slice(),
        );
    }
    Ok(output)
}

fn parse_numstat(field: &[u8]) -> GitResult<Option<u64>> {
    if field == b"-" {
        Ok(None)
    } else {
        Ok(Some(std::str::from_utf8(field)?.parse()?))
    }
}

fn parse_numstat_records(input: &[u8]) -> GitResult<Vec<(Vec<u8>, Option<u64>, Option<u64>)>> {
    let mut records = Vec::new();
    let mut cursor = 0;
    while cursor < input.len() {
        let additions_end = input[cursor..]
            .iter()
            .position(|&byte| byte == b'\t')
            .map(|offset| cursor + offset)
            .ok_or("Git 返回了无效的 numstat 记录")?;
        let additions = parse_numstat(&input[cursor..additions_end])?;
        cursor = additions_end + 1;

        let deletions_end = input[cursor..]
            .iter()
            .position(|&byte| byte == b'\t')
            .map(|offset| cursor + offset)
            .ok_or("Git 返回了无效的 numstat 记录")?;
        let deletions = parse_numstat(&input[cursor..deletions_end])?;
        cursor = deletions_end + 1;

        let path_end = input[cursor..]
            .iter()
            .position(|&byte| byte == 0)
            .map(|offset| cursor + offset)
            .ok_or("Git 返回了无效的 numstat 路径")?;
        let path = if path_end == cursor {
            cursor = path_end + 1;
            let path_end = input[cursor..]
                .iter()
                .position(|&byte| byte == 0)
                .map(|offset| cursor + offset)
                .ok_or("Git 返回了无效的 numstat 路径")?;
            let path = input[cursor..path_end].to_vec();
            cursor = path_end + 1;
            path
        } else {
            let path = input[cursor..path_end].to_vec();
            cursor = path_end + 1;
            path
        };
        records.push((path, additions, deletions));
    }
    Ok(records)
}

fn untracked_line_counts(project: &Path, path: &[u8]) -> Option<(Option<u64>, Option<u64>)> {
    use std::os::unix::ffi::OsStrExt;

    let relative = Path::new(std::ffi::OsStr::from_bytes(path));
    validate_path(project, relative).ok()?;
    let metadata = fs::symlink_metadata(project.join(relative)).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > FILE_LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW)
        .open(project.join(relative))
        .ok()?
        .take(FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > FILE_LIMIT || bytes.contains(&0) {
        return None;
    }
    let lines = bytes.iter().filter(|&&byte| byte == b'\n').count() as u64
        + u64::from(bytes.last().is_some_and(|byte| *byte != b'\n'));
    Some((Some(lines), Some(0)))
}

// File count includes untracked paths. As in git diff --numstat HEAD, line totals
// describe the net tracked change (a staged edit reverted in the worktree counts once).
pub fn summary(project: &Path) -> GitResult<Vec<u8>> {
    let entries = status(project)?;
    let count = entries.iter().filter(|&&b| b == 0).count();
    if count == 0 {
        return Ok(b"0 0 0".to_vec());
    }
    let mut head = command(project);
    head.args(["rev-parse", "--verify", "--quiet", "HEAD"]);
    let has_head = head
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?
        .success();
    // An unborn branch has no parent tree. Compute the empty tree's id with
    // the repository's hash algorithm; hash-object without -w writes nothing.
    let base = if has_head {
        "HEAD".to_owned()
    } else {
        let mut empty = command(project);
        empty.args(["hash-object", "-t", "tree", "--stdin"]);
        String::from_utf8(run(&mut empty, 128, false, false)?)?
            .trim()
            .to_owned()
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
        &base,
        "--",
        ".",
    ]);
    let numbers = run(&mut cmd, STATUS_LIMIT, false, false)?;
    let mut additions: u64 = 0;
    let mut deletions: u64 = 0;
    for row in numbers.split(|&b| b == 0).filter(|row| !row.is_empty()) {
        // A third field may contain literal tabs, newlines or non-UTF-8 bytes.
        let mut fields = row.splitn(3, |&b| b == b'\t');
        for total in [&mut additions, &mut deletions] {
            let field = fields.next().ok_or("Git 返回了无效的 numstat 记录")?;
            if field != b"-" {
                *total += std::str::from_utf8(field)?.parse::<u64>()?;
            }
        }
    }
    Ok(format!("{count} {additions} {deletions}").into_bytes())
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
    let entries = status_entries(project, &clean_path)?;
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
        assert!(resolve_commit(&repo.0, "--help").is_err());
        assert!(validate_path(&repo.0, Path::new("../escape")).is_err());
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
