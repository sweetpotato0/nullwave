use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn executable_file(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

fn binary_directories() -> Vec<PathBuf> {
    let mut directories: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|path| path.is_absolute())
        .collect();
    directories
        .extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));

    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        for path in [
            ".local/bin",
            ".volta/bin",
            ".npm-global/bin",
            ".cargo/bin",
            ".asdf/shims",
        ] {
            directories.push(home.join(path));
        }
        let nvm = env::var_os("NVM_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".nvm"));
        if let Ok(entries) = fs::read_dir(nvm.join("versions/node")) {
            let mut versions = Vec::new();
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(version) = name.to_str().and_then(|s| s.strip_prefix('v')) else {
                    continue;
                };
                if let Ok(parts) = version
                    .split('.')
                    .map(str::parse::<u32>)
                    .collect::<Result<Vec<_>, _>>()
                {
                    versions.push((parts, entry.path().join("bin")));
                }
            }
            versions.sort_unstable_by(|a, b| b.0.cmp(&a.0));
            directories.extend(versions.into_iter().map(|(_, bin)| bin));
        }
    }
    directories
}

pub fn find_codex() -> Result<PathBuf, Box<dyn Error>> {
    if let Some(configured) = env::var_os("WORKBENCH_CODEX_BIN") {
        let path = env::current_dir()?.join(configured);
        if executable_file(&path) {
            return Ok(path);
        }
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("WORKBENCH_CODEX_BIN 指向的文件无法执行：{}", path.display()),
        )
        .into());
    }
    let names = [
        "Codex.app/Contents/Resources/codex",
        "ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
    ];
    let mut apps = vec![PathBuf::from("/Applications")];
    if let Some(home) = env::var_os("HOME") {
        apps.push(PathBuf::from(home).join("Applications"));
    }
    binary_directories().into_iter().map(|dir| dir.join("codex"))
        .chain(apps.into_iter().flat_map(|dir| names.map(|name| dir.join(name))))
        .find(|path| executable_file(path))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound,
            "未找到可执行的 Codex CLI。请安装 Codex CLI，或将 WORKBENCH_CODEX_BIN 指向其完整路径。").into())
}

pub fn server_command(project: &Path, executable: &Path) -> Result<Command, Box<dyn Error>> {
    let executable = env::current_dir()?.join(executable);
    // npm's codex launcher uses /usr/bin/env node. Finder often supplies only system paths.
    let mut directories = Vec::new();
    if let Some(bin) = executable.parent() {
        directories.push(bin.to_owned());
    }
    for dir in binary_directories() {
        if !directories.contains(&dir) {
            directories.push(dir);
        }
    }
    let path: OsString = env::join_paths(directories)?;
    let mut command = Command::new(executable);
    command
        .args(["app-server", "--stdio"])
        .current_dir(project)
        .env("PATH", path);
    Ok(command)
}

pub fn run_codex(project: &Path, executable: &Path) -> Result<(), Box<dyn Error>> {
    let error = server_command(project, executable)?.exec();
    Err(error.into())
}
