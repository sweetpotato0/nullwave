//! Each session owns one PTY. All descriptor I/O stays on the worker.
use super::{activity::Activity, shell_history};
use anyhow::{Context, Result, ensure};
use gpui::{FontWeight, HighlightStyle, Keystroke, StyledText, rgb};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use std::{
    io::{ErrorKind, Read, Write},
    os::fd::BorrowedFd,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    sync::mpsc::{self, SyncSender, TryRecvError},
    thread,
    time::Duration,
    time::Instant,
};
use vt100::{Color, Parser};

pub const TOOLS: [(&str, &str, &str); 8] = [
    ("codex", "Codex CLI", "⇧⌘T"),
    ("claude", "Claude Code", "⇧⌘C"),
    ("shell", "Shell", "⌘T"),
    ("kimi", "Kimi Code", ""),
    ("grok", "Grok", ""),
    ("antigravity", "Antigravity", ""),
    ("cursor", "Cursor", ""),
    ("codebuddy", "CodeBuddy", ""),
];

#[derive(Clone, Debug, serde::Deserialize)]
pub struct AgentInstallation {
    pub id: String,
    pub path: Option<PathBuf>,
    pub source: Option<String>,
    pub version: Option<String>,
    #[serde(default)]
    pub latest_version: Option<String>,
}

pub type Operations = std::collections::HashMap<&'static str, Arc<AtomicBool>>;
pub fn scan_agents(cancel: &Operations) -> Result<Vec<AgentInstallation>> {
    let ids: Vec<_> = TOOLS
        .iter()
        .filter(|(id, _, _)| *id != "shell")
        .map(|(id, _, _)| *id)
        .collect();
    let input = super::store::agent_scan_input(&ids);
    let output = workbench_core::agents::scan_cancellable(true, &input, |id| {
        cancel.get(id).is_none_or(|t| t.load(Ordering::Acquire))
    });
    ensure!(output.len() <= 64 * 1024, "Agent 检查结果超过限制");
    let mut rows: Vec<AgentInstallation> = serde_json::from_slice(&output)?;
    rows.retain(|row| row.path.is_some());
    ensure!(rows.len() <= 56, "Agent 安装数量超过限制");
    for id in ["codex", "claude"] {
        if !rows.iter().any(|row| row.id == id) {
            continue;
        }
        if let Some(token) = cancel.get(id)
            && let Ok(Some(latest)) = latest_agent_version(id, token)
        {
            for row in rows.iter_mut().filter(|row| row.id == id) {
                row.latest_version = Some(latest.clone());
            }
        }
    }
    Ok(rows)
}

pub fn discover_all() -> [Option<PathBuf>; 8] {
    let mut tools = discover();
    let ids: Vec<_> = TOOLS
        .iter()
        .filter(|(id, _, _)| *id != "shell")
        .map(|(id, _, _)| *id)
        .collect();
    let input = super::store::agent_scan_input(&ids);
    let output = workbench_core::agents::scan_with_input(false, &input);
    if let Ok(rows) = serde_json::from_slice::<Vec<AgentInstallation>>(&output) {
        for (index, (id, _, _)) in TOOLS.iter().enumerate() {
            if *id == "shell" {
                continue;
            }
            let selected = super::store::string(&format!("nullwave.agent.path.{id}"));
            tools[index] = selected
                .and_then(|path| {
                    rows.iter().find(|row| {
                        row.id == *id
                            && row
                                .path
                                .as_ref()
                                .is_some_and(|candidate| candidate.to_string_lossy() == path)
                    })
                })
                .and_then(|row| row.path.clone())
                .or_else(|| {
                    rows.iter()
                        .find(|row| row.id == *id)
                        .and_then(|row| row.path.clone())
                });
        }
    }
    tools
}

pub fn install_agent(id: &str, cancel: &AtomicBool) -> Result<PathBuf> {
    let (package, executable) = match id {
        "codex" => ("@openai/codex", "codex"),
        "claude" => ("@anthropic-ai/claude-code", "claude"),
        _ => anyhow::bail!("该 Agent 暂不支持应用内安装和升级"),
    };
    let npm = npm_executable().ok_or_else(|| anyhow::anyhow!("未找到 npm，请先安装 Node.js"))?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("无法确定用户目录"))?;
    let prefix = home.join(".npm-global");
    let cache = home.join("Library/Caches/Nullwave/npm");
    std::fs::create_dir_all(&cache)?;
    let output = run_bounded(
        &npm,
        &[
            "install",
            "--global",
            "--prefix",
            prefix.to_str().unwrap_or_default(),
            &format!("{package}@latest"),
            "--cache",
            cache.to_str().unwrap_or_default(),
        ],
        Duration::from_secs(600),
        cancel,
    )?;
    let path = prefix.join("bin").join(executable);
    ensure!(
        is_executable(&path),
        "npm 已完成，但没有找到安装后的可执行文件。{}",
        String::from_utf8_lossy(&output)
    );
    Ok(path)
}

pub fn supports_automatic_install(id: &str) -> bool {
    matches!(id, "codex" | "claude") && npm_executable().is_some()
}

pub fn open_agent_guide(id: &str) -> Result<()> {
    let url = match id {
        "codex" => "https://developers.openai.com/codex/cli",
        "claude" => "https://docs.anthropic.com/en/docs/claude-code/setup",
        "kimi" => "https://www.kimi.com/code",
        "grok" => "https://x.ai",
        "antigravity" => "https://antigravity.google",
        "cursor" => "https://cursor.com/cli",
        "codebuddy" => "https://www.codebuddy.ai",
        _ => anyhow::bail!("未知的 Agent"),
    };
    let url = NSURL::URLWithString(&NSString::from_str(url))
        .ok_or_else(|| anyhow::anyhow!("安装说明地址无效"))?;
    ensure!(
        NSWorkspace::sharedWorkspace().openURL(&url),
        "无法打开 Agent 官方安装说明"
    );
    Ok(())
}

fn npm_executable() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|path| path.is_absolute())
        .map(|path| path.join("npm"))
        .find(|path| is_executable(path))
}

fn latest_agent_version(id: &str, cancel: &AtomicBool) -> Result<Option<String>> {
    let package = match id {
        "codex" => "@openai/codex",
        "claude" => "@anthropic-ai/claude-code",
        _ => return Ok(None),
    };
    let Some(npm) = npm_executable() else {
        return Ok(None);
    };
    let cache = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Library/Caches/Nullwave/npm");
    let package = format!("{package}");
    let cache = cache.to_string_lossy().into_owned();
    let output = run_bounded(
        &npm,
        &["view", &package, "version", "--cache", &cache],
        Duration::from_secs(20),
        cancel,
    )?;
    let value = String::from_utf8(output)?;
    Ok(value
        .split_whitespace()
        .find(|part| part.as_bytes().first().is_some_and(u8::is_ascii_digit))
        .map(str::to_owned))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

fn run_bounded(
    executable: &Path,
    arguments: &[&str],
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    ensure!(!cancel.load(Ordering::Acquire), "操作已取消");
    let mut command = Command::new(executable);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.process_group(0);
    let mut child = command.spawn()?;
    let exceeded = Arc::new(AtomicBool::new(false));
    let total = Arc::new(AtomicUsize::new(0));
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("无法读取安装器输出"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| anyhow::anyhow!("无法读取安装器错误"))?;
    let (reader_tx, reader_rx) = mpsc::channel();
    let out_exceeded = exceeded.clone();
    let out_total = total.clone();
    let out_tx = reader_tx.clone();
    thread::spawn(move || {
        let _ = out_tx.send(drain_bounded(stdout, out_total, out_exceeded));
    });
    let err_exceeded = exceeded.clone();
    let err_total = total.clone();
    thread::spawn(move || {
        let _ = reader_tx.send(drain_bounded(stderr, err_total, err_exceeded));
    });
    let started = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Acquire) {
            terminate_process_group(&mut child);
            anyhow::bail!("操作已取消")
        }
        if exceeded.load(Ordering::Acquire) {
            terminate_process_group(&mut child);
            anyhow::bail!("安装器输出超过 64 KiB");
        }
        if started.elapsed() >= timeout {
            terminate_process_group(&mut child);
            anyhow::bail!("Agent 安装或升级超时");
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        thread::sleep(Duration::from_millis(40));
    };
    let readers = (|| -> Result<(Vec<u8>, Vec<u8>)> {
        let first = reader_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| anyhow::anyhow!("安装器输出未能及时关闭"))??;
        let second = reader_rx
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| anyhow::anyhow!("安装器错误流未能及时关闭"))??;
        Ok((first, second))
    })();
    let (mut output, stderr) = match readers {
        Ok(readers) => readers,
        Err(error) => {
            terminate_process_group(&mut child);
            return Err(error);
        }
    };
    output.extend(stderr);
    ensure!(
        status.success(),
        "npm 安装失败：{}",
        String::from_utf8_lossy(&output)
    );
    Ok(output)
}

fn drain_bounded(
    mut stream: impl Read,
    total: Arc<AtomicUsize>,
    exceeded: Arc<AtomicBool>,
) -> Result<Vec<u8>> {
    const LIMIT: usize = 64 * 1024;
    let mut output = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Ok(output);
        }
        if total
            .fetch_add(count, Ordering::AcqRel)
            .saturating_add(count)
            > LIMIT
        {
            exceeded.store(true, Ordering::Release);
        } else {
            output.extend_from_slice(&buffer[..count]);
        }
    }
}

fn terminate_process_group(child: &mut std::process::Child) {
    unsafe {
        let _ = libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn discover() -> [Option<PathBuf>; 8] {
    use std::os::unix::fs::PermissionsExt;
    let agents = workbench_core::agents::installed();
    TOOLS.map(|(id, _, _)| {
        if id == "shell" {
            let path = std::env::var_os("WORKBENCH_SHELL_BIN")
                .or_else(|| std::env::var_os("SHELL"))
                .map(PathBuf::from)
                .unwrap_or_else(|| "/bin/zsh".into());
            (path.is_absolute()
                && path
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
            .then_some(path)
        } else {
            agents
                .iter()
                .find(|(name, _)| *name == id)
                .map(|(_, path)| path.clone())
        }
    })
}

enum Input {
    Bytes(Vec<u8>),
    Size(u16, u16),
}
pub enum Output {
    Bytes(Vec<u8>),
    Exit(String),
}
pub struct Terminal {
    pub estimate: workbench_core::TerminalEstimate,
    tx: SyncSender<Input>,
    grid: Parser<shell_history::History>,
    pub input_version: uuid::Uuid,
    pub draft: bool,
    pub last_output: Option<Instant>,
    pub launch: uuid::Uuid,
    pub exit: Option<String>,
}
fn dims(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}
fn run(
    root: &Path,
    exe: &Path,
    shell_token: Option<uuid::Uuid>,
    arguments: Vec<String>,
    rx: mpsc::Receiver<Input>,
    tx: &async_channel::Sender<Output>,
) -> Result<String> {
    let pair = native_pty_system().openpty(dims(24, 80))?;
    let mut command = CommandBuilder::new(exe);
    command.cwd(root);
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    let _hooks = shell_token
        .map(|token| shell_history::configure(&mut command, exe, token))
        .transpose()?;
    command.args(arguments);
    if let Some(dir) = exe.parent() {
        let path = std::env::var_os("PATH").unwrap_or_default();
        command.env(
            "PATH",
            std::env::join_paths(
                std::iter::once(dir.to_owned())
                    .chain(std::env::split_paths(&path).filter(|p| p.is_absolute())),
            )?,
        );
    }
    let raw = pair.master.as_raw_fd().context("无法获取终端描述符")?;
    // SAFETY: the master owns this descriptor for the entire polling loop. Duplicates share O_NONBLOCK.
    let fd = unsafe { BorrowedFd::borrow_raw(raw) };
    fcntl_setfl(fd, fcntl_getfl(fd)? | OFlags::NONBLOCK)?;
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let mut child = pair.slave.spawn_command(command)?;
    drop(pair.slave);
    let result = (|| -> Result<Option<String>> {
        let mut buffer = [0; 8192];
        let mut pending = Vec::new();
        let mut offset = 0;
        loop {
            if tx.is_closed() {
                return Ok(None);
            }
            if offset == pending.len() {
                match rx.try_recv() {
                    Ok(Input::Bytes(bytes)) => {
                        pending = bytes;
                        offset = 0;
                    }
                    Ok(Input::Size(rows, cols)) => pair.master.resize(dims(rows, cols))?,
                    Err(TryRecvError::Disconnected) => return Ok(None),
                    Err(TryRecvError::Empty) => {}
                }
            }
            let mut poll = libc::pollfd {
                fd: raw,
                events: libc::POLLIN
                    | if offset < pending.len() {
                        libc::POLLOUT
                    } else {
                        0
                    },
                revents: 0,
            };
            // SAFETY: poll is one valid record and raw is borrowed from the live master.
            if unsafe { libc::poll(&mut poll, 1, 16) } < 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() == ErrorKind::Interrupted {
                    continue;
                }
                return Err(e.into());
            }
            if poll.revents & libc::POLLIN != 0 {
                match reader.read(&mut buffer) {
                    Ok(n) if n > 0 => {
                        if tx
                            .send_blocking(Output::Bytes(buffer[..n].to_vec()))
                            .is_err()
                        {
                            return Ok(None);
                        }
                    }
                    Err(e)
                        if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) => {}
                    Err(e) if e.raw_os_error() != Some(libc::EIO) => return Err(e.into()),
                    _ => break,
                }
            } else if poll.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                break;
            } else if let Some(status) = child.try_wait()? {
                return Ok(Some(status.to_string()));
            }
            if poll.revents & libc::POLLOUT != 0 {
                match writer.write(&pending[offset..]) {
                    Ok(0) => break,
                    Ok(n) => offset += n,
                    Err(e)
                        if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(None)
    })();
    drop(writer);
    drop(reader);
    drop(pair.master);
    if let Ok(Some(status)) = result {
        return Ok(status);
    }
    for _ in 0..10 {
        if let Ok(Some(status)) = child.try_wait() {
            return result.map(|_| status.to_string());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // The PTY child creates its own session. Do not signal the caller's process group.
    if let Some(pid) = child.process_id() {
        unsafe {
            if libc::getpgid(pid as i32) == pid as i32 {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
        }
    }
    let _ = child.kill();
    let status = child.wait()?;
    result.map(|_| status.to_string())
}
impl Terminal {
    pub fn start_command(
        root: PathBuf,
        exe: PathBuf,
        tool: usize,
        arguments: Vec<String>,
    ) -> Result<(Self, async_channel::Receiver<Output>)> {
        ensure!(
            arguments.len() <= 16
                && arguments
                    .iter()
                    .all(|arg| arg.len() <= 8192 && !arg.contains('\0')),
            "终端参数无效"
        );
        let shell_token = (tool == 2).then(uuid::Uuid::new_v4);
        let mut history = shell_history::History::new(shell_token);
        if matches!(tool, 0 | 1 | 4 | 5) {
            history.app = Some(TOOLS[tool].0);
        }
        let (tx, rx) = mpsc::sync_channel(64);
        let (out, events) = async_channel::bounded(16);
        std::thread::Builder::new()
            .name("nullwave-pty".into())
            .spawn(move || {
                let result = run(&root, &exe, shell_token, arguments, rx, &out)
                    .unwrap_or_else(|e| format!("终端错误 · {e}"));
                let _ = out.send_blocking(Output::Exit(result));
            })?;
        Ok((
            Self {
                tx,
                estimate: Default::default(),
                grid: Parser::new_with_callbacks(24, 80, 1000, history),
                input_version: uuid::Uuid::new_v4(),
                draft: false,
                last_output: None,
                launch: uuid::Uuid::new_v4(),
                exit: None,
            },
            events,
        ))
    }
    pub fn receive(&mut self, msg: Output) {
        match msg {
            Output::Bytes(data) => {
                self.last_output = Some(Instant::now());
                self.estimate.update(&data);
                self.grid.process(&data);
                if std::mem::take(&mut self.grid.callbacks_mut().status_query) {
                    // A status negotiation is not typed input and must not clear a draft.
                    let _ = self.tx.try_send(Input::Bytes(b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\".to_vec()));
                }
            }
            Output::Exit(status) => self.exit = Some(status),
        }
    }
    pub fn write(&mut self, mut data: Vec<u8>, paste: bool) -> Result<()> {
        ensure!(data.len() <= 64 * 1024, "单次终端输入不可超过 64 KiB");
        let draft = paste || !matches!(data.as_slice(), b"\r" | b"\x03" | b"\x15");
        if paste && self.grid.screen().bracketed_paste() {
            data = [b"\x1b[200~".as_slice(), &data, b"\x1b[201~"].concat()
        }
        self.grid.screen_mut().set_scrollback(0);
        self.tx
            .try_send(Input::Bytes(data))
            .map_err(|_| anyhow::anyhow!("终端已退出或输入过快"))?;
        self.input_version = uuid::Uuid::new_v4();
        self.draft = draft;
        Ok(())
    }
    pub fn run_version(&self) -> u64 {
        self.grid.callbacks().run_version
    }
    pub fn activity(&self) -> Activity {
        match self.exit.as_deref() {
            Some("Success") => Activity::Exited,
            Some(_) => Activity::Failed,
            None => self.grid.callbacks().activity,
        }
    }
    pub fn prompts(&self) -> impl Iterator<Item = &String> {
        self.grid.callbacks().entries.iter()
    }
    pub fn paste_prompt(&mut self, text: &str, shell: bool) -> Result<()> {
        ensure!(self.exit.is_none(), "终端已退出");
        let safe = shell_history::paste(text, shell || !self.grid.screen().bracketed_paste());
        ensure!(!safe.trim().is_empty(), "无法回填空提示词");
        self.write(safe.into_bytes(), true)
    }
    pub fn agent_frame(&self) -> Vec<String> {
        let screen = self.grid.screen();
        if screen.scrollback() != 0 {
            return vec![];
        }
        screen
            .contents()
            .lines()
            .rev()
            .take(120)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(512).collect())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }
    pub fn submit_agent(&mut self, prompt: &str) -> Result<()> {
        ensure!(
            !self.draft && self.exit.is_none() && self.grid.screen().scrollback() == 0,
            "终端有草稿、已退出或正在浏览记录"
        );
        ensure!(
            !prompt.trim().is_empty()
                && prompt.len() <= 8192
                && !prompt.trim_start().starts_with(['!', '/'])
                && !prompt
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t')),
            "CLI 仅接受普通文字"
        );
        let bytes = if self.grid.screen().bracketed_paste() {
            format!("\x1b[200~{prompt}\x1b[201~\r")
        } else {
            format!("{}\r", prompt.replace(['\r', '\n', '\t'], " "))
        };
        self.tx
            .try_send(Input::Bytes(bytes.into_bytes()))
            .map_err(|_| anyhow::anyhow!("终端已退出或输入过快"))?;
        self.grid.callbacks_mut().push(prompt.to_owned());
        Ok(())
    }
    pub fn scroll(&mut self, delta: isize) {
        let screen = self.grid.screen_mut();
        screen.set_scrollback(screen.scrollback().saturating_add_signed(delta));
    }
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (r, c) = (rows.clamp(3, 150), cols.clamp(10, 360));
        if self.grid.screen().size() != (r, c) && self.tx.try_send(Input::Size(r, c)).is_ok() {
            self.grid.screen_mut().set_size(r, c)
        }
    }
    pub fn key(&self, key: &Keystroke) -> Option<Vec<u8>> {
        let k = key.key.as_str();
        let m = key.modifiers;
        if m.platform {
            return None;
        }
        if m.control && k.len() == 1 {
            return Some(vec![k.as_bytes()[0] & 31]);
        }
        if let Some(code) = match k {
            "up" => Some('A'),
            "down" => Some('B'),
            "right" => Some('C'),
            "left" => Some('D'),
            "home" => Some('H'),
            "end" => Some('F'),
            _ => None,
        } {
            return Some(
                format!(
                    "\x1b{}{code}",
                    if self.grid.screen().application_cursor() {
                        'O'
                    } else {
                        '['
                    }
                )
                .into_bytes(),
            );
        }
        Some(
            match k {
                "enter" => "\r",
                "tab" if m.shift => "\x1b[Z",
                "tab" => "\t",
                "backspace" => "\x7f",
                "escape" => "\x1b",
                "delete" => "\x1b[3~",
                "pageup" => "\x1b[5~",
                "pagedown" => "\x1b[6~",
                _ => return None,
            }
            .as_bytes()
            .to_vec(),
        )
    }
    pub fn contents(&self) -> String {
        self.grid.screen().contents()
    }
    pub fn lines(&self, focused: bool) -> Vec<StyledText> {
        let screen = self.grid.screen();
        let (rows, cols) = screen.size();
        let cursor = screen.cursor_position();
        (0..rows)
            .map(|row| {
                let mut text = String::new();
                let mut runs = Vec::new();
                let mut last = None;
                let mut start = 0;
                for col in 0..cols {
                    let Some(cell) = screen.cell(row, col) else {
                        continue;
                    };
                    if cell.is_wide_continuation() {
                        continue;
                    }
                    let caret = focused
                        && !screen.hide_cursor()
                        && screen.scrollback() == 0
                        && (row, col) == cursor;
                    let mut fg = ink(cell.fgcolor(), super::theme_text());
                    let mut bg = ink(cell.bgcolor(), super::theme_base());
                    if cell.inverse() {
                        std::mem::swap(&mut fg, &mut bg)
                    }
                    if caret {
                        fg = super::theme_base();
                        bg = super::theme_accent();
                    }
                    let style = (fg, bg, cell.bold());
                    if last != Some(style) {
                        if let Some(prev) = last {
                            runs.push((start..text.len(), highlight(prev)))
                        }
                        last = Some(style);
                        start = text.len();
                    }
                    if cell.has_contents() {
                        text.push_str(cell.contents())
                    } else {
                        text.push(' ')
                    }
                }
                if let Some(style) = last {
                    runs.push((start..text.len(), highlight(style)))
                }
                StyledText::new(text).with_highlights(runs)
            })
            .collect()
    }
}
fn highlight((fg, bg, bold): (u32, u32, bool)) -> HighlightStyle {
    HighlightStyle {
        color: Some(rgb(fg).into()),
        background_color: (bg != super::theme_base()).then(|| rgb(bg).into()),
        font_weight: bold.then_some(FontWeight::BOLD),
        ..Default::default()
    }
}
fn ink(c: Color, default: u32) -> u32 {
    const PALETTE: [u32; 16] = [
        0x101318, 0xf87171, 0x4ade80, 0xf2a950, 0x77a1ff, 0xc4a7ff, 0x5ce1e6, 0xd1d9e6, 0x7f8c9f,
        0xff9999, 0x8ee7ce, 0xffde86, 0x99bbff, 0xe4beff, 0x93f9fc, 0xffffff,
    ];
    match c {
        Color::Default => default,
        Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
        Color::Idx(n @ 0..16) => PALETTE[n as usize],
        Color::Idx(n @ 16..232) => {
            let v = n - 16;
            let f = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
            u32::from_be_bytes([0, f(v / 36), f(v / 6 % 6), f(v % 6)])
        }
        Color::Idx(n) => u32::from(8 + 10 * (n - 232)) * 0x10101,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_probe_reaps_process_group() {
        let cancelled = AtomicBool::new(false);
        let started = Instant::now();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(80));
                cancelled.store(true, Ordering::Release);
            });
            let e = run_bounded(
                Path::new("/bin/sleep"),
                &["10"],
                Duration::from_secs(5),
                &cancelled,
            )
            .unwrap_err();
            assert!(e.to_string().contains("已取消"));
        });
        assert!(started.elapsed() < Duration::from_secs(3));
    }
    #[test]
    fn shell_in_real_pty() -> Result<()> {
        let root = tempfile::tempdir()?;
        let (mut term, events) =
            Terminal::start_command(root.path().to_owned(), "/bin/sh".into(), 2, vec![])?;
        term.resize(28, 92);
        term.write(
            b"stty size; printf '\\033[31m\\344\\270\\255\\346\\226\\207\\033[0m\\n'; exit 0\r"
                .to_vec(),
            false,
        )?;
        for _ in 0..200 {
            while let Ok(msg) = events.try_recv() {
                term.receive(msg)
            }
            if term.exit.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(term.exit.is_some());
        assert!(term.contents().contains("28 92"));
        assert!(term.contents().contains("中文"));
        assert!(term.write(vec![0; 65537], true).is_err());
        Ok(())
    }
}
