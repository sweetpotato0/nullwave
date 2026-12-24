use std::env;
use std::fmt::Write as FormatWrite;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(unix)]
use std::os::unix::process::CommandExt;

const INPUT_LIMIT: usize = 64 * 1024;
const OUTPUT_LIMIT: usize = 8 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_INSTALLATIONS_PER_TOOL: usize = 8;
const VERSION_WORKERS: usize = 3;

#[derive(Clone, Copy)]
struct ToolInfo {
    id: &'static str,
    names: &'static [&'static str],
    npm_package: Option<&'static str>,
}

const TOOLS: &[ToolInfo] = &[
    ToolInfo {
        id: "codex",
        names: &["codex"],
        npm_package: Some("@openai/codex"),
    },
    ToolInfo {
        id: "claude",
        names: &["claude"],
        npm_package: Some("@anthropic-ai/claude-code"),
    },
    ToolInfo {
        id: "kimi",
        names: &["kimi", "kimi-cli"],
        npm_package: None,
    },
    ToolInfo {
        id: "grok",
        names: &["grok", "grok-cli"],
        npm_package: None,
    },
    ToolInfo {
        id: "antigravity",
        names: &["agy", "antigravity-cli"],
        npm_package: None,
    },
    ToolInfo {
        id: "cursor",
        names: &["cursor-agent"],
        npm_package: None,
    },
    ToolInfo {
        id: "codebuddy",
        names: &["codebuddy"],
        npm_package: None,
    },
];

#[derive(Debug)]
struct AgentRecord {
    id: &'static str,
    path: Option<String>,
    source: Option<&'static str>,
    version: Option<String>,
}

#[derive(Default)]
struct ConfiguredPaths {
    active: Option<PathBuf>,
    added: Vec<PathBuf>,
}

fn json_string(value: Option<&str>) -> String {
    let Some(value) = value else {
        return "null".to_owned();
    };
    let mut encoded = String::with_capacity(value.len() + 2);
    encoded.push('"');
    for character in value.chars() {
        match character {
            '"' => encoded.push_str("\\\""),
            '\\' => encoded.push_str("\\\\"),
            '\u{0008}' => encoded.push_str("\\b"),
            '\u{000c}' => encoded.push_str("\\f"),
            '\n' => encoded.push_str("\\n"),
            '\r' => encoded.push_str("\\r"),
            '\t' => encoded.push_str("\\t"),
            character if character < ' ' => {
                let _ = write!(encoded, "\\u{:04x}", character as u32);
            }
            character => encoded.push(character),
        }
    }
    encoded.push('"');
    encoded
}

fn encode_records(records: &[AgentRecord]) -> Vec<u8> {
    let mut output = String::with_capacity(records.len() * 160 + 2);
    output.push('[');
    for (index, record) in records.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        let _ = write!(
            output,
            "{{\"id\":{},\"path\":{},\"source\":{},\"version\":{}}}",
            json_string(Some(record.id)),
            json_string(record.path.as_deref()),
            json_string(record.source),
            json_string(record.version.as_deref())
        );
    }
    output.push(']');
    output.into_bytes()
}

fn executable_file(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && is_executable(&metadata))
}

fn locate(
    tool: ToolInfo,
    configured: &std::collections::HashMap<String, ConfiguredPaths>,
    directories: &[PathBuf],
) -> Vec<PathBuf> {
    let saved = configured.get(tool.id);
    let mut candidates = saved
        .and_then(|paths| paths.active.clone())
        .into_iter()
        .collect::<Vec<_>>();
    if let Some(saved) = saved {
        candidates.extend(saved.added.iter().cloned());
    }
    if tool.id == "codex" {
        candidates.extend(app_paths());
    }
    candidates.extend(
        directories
            .iter()
            .flat_map(|directory| tool.names.iter().map(move |name| directory.join(name))),
    );
    let mut seen = std::collections::HashSet::new();
    candidates
        .into_iter()
        .filter(|path| executable_file(path))
        .filter(|path| {
            // Keep the first user-selected alias while collapsing duplicate PATH entries
            // and symlinks that resolve to the same installed executable.
            let identity = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
            seen.insert(identity)
        })
        .take(MAX_INSTALLATIONS_PER_TOOL)
        .collect()
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &fs::Metadata) -> bool {
    true
}

fn search_directories() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(path) = env::var_os("PATH") {
        paths.extend(env::split_paths(&path).filter(|path| path.is_absolute()));
    }
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        for relative in [
            ".local/bin",
            ".cargo/bin",
            ".volta/bin",
            ".npm-global/bin",
            ".bun/bin",
            ".asdf/shims",
            ".kimi/bin",
            ".kimi-code/bin",
            ".antigravity/bin",
            ".cursor/bin",
            ".codebuddy/bin",
        ] {
            paths.push(home.join(relative));
        }
        let nvm = env::var_os("NVM_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".nvm"));
        if let Ok(entries) = fs::read_dir(nvm.join("versions/node")) {
            let mut versions: Vec<_> = entries
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name();
                    let version = name.to_str()?.strip_prefix('v')?;
                    let parts = version
                        .split('.')
                        .map(str::parse::<u32>)
                        .collect::<Result<Vec<_>, _>>()
                        .ok()?;
                    Some((parts, entry.path().join("bin")))
                })
                .collect();
            versions.sort_unstable_by(|left, right| right.0.cmp(&left.0));
            paths.extend(versions.into_iter().map(|(_, path)| path));
        }
    }
    paths.extend([
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
        PathBuf::from("/usr/sbin"),
        PathBuf::from("/sbin"),
    ]);

    let mut seen = std::collections::HashSet::new();
    paths.retain(|path| seen.insert(path.clone()));
    paths
}

fn app_paths() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = env::var_os("HOME") {
        roots.push(PathBuf::from(home).join("Applications"));
    }
    roots
        .into_iter()
        .flat_map(|root| {
            [
                "Codex.app/Contents/Resources/codex",
                "ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex",
            ]
            .map(|relative| root.join(relative))
        })
        .collect()
}

fn configured_paths(input: &[u8]) -> std::collections::HashMap<String, ConfiguredPaths> {
    let mut configured = std::collections::HashMap::new();
    for line in input.split(|byte| *byte == b'\n') {
        let Some(separator) = line.iter().position(|byte| *byte == b'\t') else {
            continue;
        };
        let Ok(id) = std::str::from_utf8(&line[..separator]) else {
            continue;
        };
        let rest = &line[separator + 1..];
        let (role, raw_path) =
            if let Some(next_separator) = rest.iter().position(|byte| *byte == b'\t') {
                let Ok(role) = std::str::from_utf8(&rest[..next_separator]) else {
                    continue;
                };
                (role, &rest[next_separator + 1..])
            } else {
                // Accept the original two-field protocol as an active path.
                ("active", rest)
            };
        if role != "active" && role != "added" {
            continue;
        }
        let Ok(path) = std::str::from_utf8(raw_path) else {
            continue;
        };
        if TOOLS.iter().any(|tool| tool.id == id) {
            let path = PathBuf::from(path);
            if path.is_absolute() && executable_file(&path) {
                let entry = configured
                    .entry(id.to_owned())
                    .or_insert_with(ConfiguredPaths::default);
                if role == "active" {
                    entry.active = Some(path);
                } else if entry.added.len() < MAX_INSTALLATIONS_PER_TOOL {
                    entry.added.push(path);
                }
            }
        }
    }
    configured
}

fn read_input() -> Vec<u8> {
    let mut input = Vec::new();
    let _ = io::stdin()
        .lock()
        .take((INPUT_LIMIT + 1) as u64)
        .read_to_end(&mut input);
    if input.len() > INPUT_LIMIT {
        Vec::new()
    } else {
        input
    }
}

fn source(tool: ToolInfo, path: &Path) -> &'static str {
    if let Some(package) = tool.npm_package {
        let resolved_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if resolved_path
            .to_string_lossy()
            .contains(&format!("/node_modules/{package}/"))
        {
            return "npm";
        }
    }
    "system"
}

fn terminate_process_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    unsafe {
        let _ = kill(-(child.id() as i32), 9);
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn set_nonblocking(file: &impl AsRawFd) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    const O_NONBLOCK: i32 = 0x0004;
    #[cfg(not(target_os = "macos"))]
    const O_NONBLOCK: i32 = 0x0800;
    const F_GETFL: i32 = 3;
    const F_SETFL: i32 = 4;

    unsafe extern "C" {
        fn fcntl(fd: i32, command: i32, argument: i32) -> i32;
    }

    let flags = unsafe { fcntl(file.as_raw_fd(), F_GETFL, 0) };
    if flags < 0 || unsafe { fcntl(file.as_raw_fd(), F_SETFL, flags | O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(unix))]
fn set_nonblocking(_: &impl Read) -> io::Result<()> {
    Ok(())
}

fn drain_probe_stream<R: Read>(
    stream: &mut R,
    output: &mut Vec<u8>,
    closed: &mut bool,
) -> io::Result<()> {
    if *closed {
        return Ok(());
    }
    loop {
        let mut buffer = [0; 4096];
        match stream.read(&mut buffer) {
            Ok(0) => {
                *closed = true;
                return Ok(());
            }
            Ok(count) => {
                if output.len().saturating_add(count) > OUTPUT_LIMIT {
                    return Err(io::Error::other("agent version output exceeded limit"));
                }
                output.extend_from_slice(&buffer[..count]);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}

fn read_probe_output(mut child: std::process::Child, cancel: &dyn Fn() -> bool) -> Option<String> {
    let mut stdout = child.stdout.take()?;
    let mut stderr = child.stderr.take()?;
    if set_nonblocking(&stdout).is_err() || set_nonblocking(&stderr).is_err() {
        terminate_process_group(&mut child);
        return None;
    }
    let started = Instant::now();
    let mut status = None;
    let mut exited_at = None;
    let mut stdout_closed = false;
    let mut stderr_closed = false;
    let mut bytes = Vec::with_capacity(OUTPUT_LIMIT);
    loop {
        if cancel()
            || drain_probe_stream(&mut stdout, &mut bytes, &mut stdout_closed).is_err()
            || drain_probe_stream(&mut stderr, &mut bytes, &mut stderr_closed).is_err()
        {
            terminate_process_group(&mut child);
            return None;
        }
        if status.is_none() {
            match child.try_wait() {
                Ok(Some(result)) => {
                    status = Some(result);
                    exited_at = Some(Instant::now());
                }
                Ok(None) if started.elapsed() >= PROBE_TIMEOUT => {
                    terminate_process_group(&mut child);
                    return None;
                }
                Ok(None) => {}
                Err(_) => {
                    terminate_process_group(&mut child);
                    return None;
                }
            }
        }
        if status.is_some() && stdout_closed && stderr_closed {
            break;
        }
        // A CLI helper may inherit the pipes after its parent exits. Keep a brief
        // drain window, then close the pipes instead of waiting on that helper.
        if exited_at.is_some_and(|time| time.elapsed() >= Duration::from_millis(100)) {
            terminate_process_group(&mut child);
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    if !status.is_some_and(|result| result.success()) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(unix)]
unsafe extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
    fn setpgid(pid: i32, process_group: i32) -> i32;
}

fn version(path: &Path, cancel: &dyn Fn() -> bool) -> Option<String> {
    if cancel() {
        return None;
    }
    let mut command = Command::new(path);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    unsafe {
        command.pre_exec(|| {
            if setpgid(0, 0) == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        });
    }
    let child = command.spawn().ok()?;
    let output = read_probe_output(child, cancel)?;
    let mut token = None;
    for part in output.split_whitespace() {
        let clean = part.trim_matches(|character: char| {
            !character.is_ascii_alphanumeric()
                && character != '.'
                && character != '-'
                && character != '+'
        });
        let pieces: Vec<_> = clean.split('.').collect();
        if pieces.len() >= 2
            && pieces[..2]
                .iter()
                .all(|piece| piece.chars().all(|character| character.is_ascii_digit()))
        {
            token = Some(clean.to_owned());
            break;
        }
    }
    token
}

/// Desktop discovery must never read the CLI configuration stream on stdin.
pub fn installed() -> Vec<(&'static str, PathBuf)> {
    let directories = search_directories();
    let configured = std::collections::HashMap::new();
    TOOLS
        .iter()
        .filter_map(|tool| {
            let key = format!("WORKBENCH_{}_BIN", tool.id.to_uppercase());
            let path = match env::var_os(key).filter(|s| !s.is_empty()) {
                Some(path) => PathBuf::from(path),
                None => locate(*tool, &configured, &directories)
                    .into_iter()
                    .next()?,
            };
            (path.is_absolute() && executable_file(&path)).then_some((tool.id, path))
        })
        .collect()
}

pub fn scan(with_versions: bool) -> Vec<u8> {
    scan_with_input(with_versions, &read_input())
}

/// Scan Agent installations using an explicit configuration protocol. The
/// desktop embedding uses this entry point instead of stdin so the app can
/// refresh in the background and preserve user-added executable paths.
pub fn scan_with_input(with_versions: bool, input: &[u8]) -> Vec<u8> {
    scan_cancellable(with_versions, input, |_| false)
}

pub fn scan_cancellable(
    with_versions: bool,
    input: &[u8],
    cancelled: impl Fn(&str) -> bool + Sync,
) -> Vec<u8> {
    let configured = configured_paths(input);
    let directories = search_directories();
    let locations: Vec<_> = TOOLS
        .iter()
        .copied()
        .map(|tool| (tool, locate(tool, &configured, &directories)))
        .collect();

    let versions = if with_versions {
        let jobs: Vec<_> = locations
            .iter()
            .flat_map(|(tool, paths)| paths.iter().cloned().map(move |path| (tool.id, path)))
            .collect();
        let mut versions = std::collections::HashMap::new();
        for batch in jobs.chunks(VERSION_WORKERS) {
            std::thread::scope(|scope| {
                let cancelled = &cancelled;
                let handles: Vec<_> = batch
                    .iter()
                    .map(|(id, path)| {
                        let id = *id;
                        let path = path.clone();
                        (
                            id,
                            path.clone(),
                            scope.spawn(move || version(&path, &|| cancelled(id))),
                        )
                    })
                    .collect();
                for (id, path, handle) in handles {
                    versions.insert((id, path.clone()), handle.join().ok().flatten());
                }
            });
        }
        versions
    } else {
        std::collections::HashMap::new()
    };

    let mut records = Vec::new();
    for (tool, paths) in locations {
        if paths.is_empty() {
            records.push(AgentRecord {
                id: tool.id,
                path: None,
                source: None,
                version: None,
            });
        } else {
            records.extend(paths.into_iter().map(|path| {
                let current_version = versions.get(&(tool.id, path.clone())).cloned().flatten();
                AgentRecord {
                    id: tool.id,
                    path: Some(path.to_string_lossy().into_owned()),
                    source: Some(source(tool, &path)),
                    version: current_version,
                }
            }));
        }
    }
    encode_records(&records)
}
