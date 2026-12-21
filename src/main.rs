mod agents;
mod codex;
mod collaboration;
use workbench_core::{git, search};
mod rollout;

use std::error::Error;
use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().and_then(|value| value.to_str()) == Some("collaboration-worker") {
        let [_, flag, path] = args.as_slice() else {
            return Err("Usage: workbench-core collaboration-worker --store PATH".into());
        };
        if flag != "--store" {
            return Err("Expected --store PATH".into());
        }
        return collaboration::worker::run_path(Path::new(path));
    }
    let [action, flag, directory] = args.as_slice() else {
        return Err("Usage: workbench-core <codex|codex-path|agents|agent-versions|status|git-status|git-summary|diff|git-blame|git-history|git-graph|git-commit|git-commit-file|git-snapshot|git-files|git-compare|file-search|content-search|rollout-usage> --project DIRECTORY".into());
    };
    if flag != "--project" {
        return Err("Expected --project DIRECTORY".into());
    }
    let project = Path::new(directory).canonicalize()?;
    if !project.is_dir() {
        return Err("所选项目必须是目录。".into());
    }
    let output = match action.to_str() {
        Some("rollout-usage") => {
            let mut input = io::stdin().lock();
            rollout::run(&mut input, &project)?
        }
        Some("codex") => return codex::run_codex(&project, &codex::find_codex()?),
        Some("codex-path") => codex::find_codex()?.as_os_str().as_bytes().to_vec(),
        Some("agents") => agents::scan(false),
        Some("agent-versions") => agents::scan(true),
        Some("status") => git::status(&project)?,
        Some("git-status") => git::status_with_stats(&project)?,
        Some("git-summary") => git::summary(&project)?,
        Some("diff") => {
            // Preserve the exact bytes from porcelain status, including newlines in filenames.
            let mut name = Vec::new();
            io::stdin().take(8193).read_to_end(&mut name)?;
            if name.len() > 8192 || name.contains(&0) {
                return Err("文件路径无效。".into());
            }
            git::diff(&project, Path::new(OsStr::from_bytes(&name)))?
        }
        Some("git-blame") => {
            let mut path = Vec::new();
            io::stdin().take(8193).read_to_end(&mut path)?;
            if path.len() > 8192 || path.contains(&0) {
                return Err("文件路径无效。".into());
            }
            git::blame(&project, Path::new(OsStr::from_bytes(&path)))?
        }
        Some("git-history") => {
            let mut path = Vec::new();
            io::stdin().take(8193).read_to_end(&mut path)?;
            if path.len() > 8192 || path.contains(&0) {
                return Err("文件路径无效。".into());
            }
            git::history(&project, Path::new(OsStr::from_bytes(&path)))?
        }
        Some("git-nested") => {
            let mut input = Vec::new();
            io::stdin().take(8193).read_to_end(&mut input)?;
            if input.len() > 8192 || input.contains(&0) {
                return Err("仓库路径无效。".into());
            }
            git::nested_repository(&project, Path::new(OsStr::from_bytes(&input)))?
        }
        Some("git-graph") => git::graph(&project)?,
        Some("git-commit") => {
            let mut revision = String::new();
            io::stdin().take(129).read_to_string(&mut revision)?;
            if revision.len() > 128 {
                return Err("提交编号无效。".into());
            }
            git::commit_diff(&project, revision.trim(), None)?
        }
        Some("git-commit-file") => {
            let mut input = Vec::new();
            io::stdin().take(8193).read_to_end(&mut input)?;
            let split = input
                .iter()
                .position(|byte| *byte == 0)
                .ok_or("提交和路径无效。")?;
            let revision = std::str::from_utf8(&input[..split])?;
            let path = &input[split + 1..];
            if path.is_empty() || path.len() > 8192 {
                return Err("文件路径无效。".into());
            }
            git::commit_diff(&project, revision, Some(Path::new(OsStr::from_bytes(path))))?
        }
        Some("git-snapshot") => {
            let mut input = Vec::new();
            io::stdin().take(8193).read_to_end(&mut input)?;
            let split = input
                .iter()
                .position(|byte| *byte == 0)
                .ok_or("版本和路径无效。")?;
            let revision = std::str::from_utf8(&input[..split])?;
            let path = &input[split + 1..];
            if path.is_empty() || path.len() > 8192 {
                return Err("文件路径无效。".into());
            }
            git::snapshot(&project, revision, Path::new(OsStr::from_bytes(path)))?
        }
        Some("git-files") => {
            let mut revision = String::new();
            io::stdin().take(129).read_to_string(&mut revision)?;
            git::changed_files(&project, revision.trim())?
        }
        Some("git-compare") => {
            let mut pair = String::new();
            io::stdin().take(260).read_to_string(&mut pair)?;
            let fields: Vec<_> = pair.split_whitespace().collect();
            if fields.len() != 2 {
                return Err("请提供两个提交编号。".into());
            }
            git::compare(&project, fields[0], fields[1], None)?
        }
        Some("file-search") | Some("content-search") => {
            let mut input = Vec::new();
            io::stdin().take(4097).read_to_end(&mut input)?;
            if input.len() > 4096 || input.contains(&0) {
                return Err("搜索内容无效。".into());
            }
            let query = std::str::from_utf8(&input)?;
            if action == OsStr::new("file-search") {
                search::files(&project, query)?
            } else {
                search::content(&project, query)?
            }
        }
        _ => return Err("未知的工作台操作。".into()),
    };
    io::stdout().lock().write_all(&output)?;
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            std::process::ExitCode::FAILURE
        }
    }
}
