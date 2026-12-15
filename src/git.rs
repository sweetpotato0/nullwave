use std::error::Error;
use std::fs;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};
use std::process::{Command, Stdio};
use std::thread;

const STATUS_LIMIT: usize = 4 * 1024 * 1024;
const DIFF_LIMIT: usize = 512 * 1024;
const BLAME_LIMIT: usize = 32 * 1024 * 1024;
const FILE_LIMIT: u64 = 8 * 1024 * 1024;
type GitResult<T> = Result<T, Box<dyn Error>>;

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
