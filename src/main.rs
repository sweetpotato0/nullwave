mod codex;
mod git;

use std::error::Error;
use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [action, flag, directory] = args.as_slice() else {
        return Err(
            "Usage: workbench-core <codex|codex-path|status|git-summary|diff|git-blame> --project DIRECTORY"
                .into(),
        );
    };
    if flag != "--project" {
        return Err("Expected --project DIRECTORY".into());
    }
    let project = Path::new(directory).canonicalize()?;
    if !project.is_dir() {
        return Err("所选项目必须是目录。".into());
    }
    let output = match action.to_str() {
        Some("codex") => return codex::run_codex(&project, &codex::find_codex()?),
        Some("codex-path") => codex::find_codex()?.as_os_str().as_bytes().to_vec(),
        Some("status") => git::status(&project)?,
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
