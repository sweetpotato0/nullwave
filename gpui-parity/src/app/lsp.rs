use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    env,
    ffi::OsString,
    io::{BufRead, BufReader, Write},
    path::{Component, Path, PathBuf},
    process::{Child, ChildStdin, Command as ProcessCommand, Stdio},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread::{self, JoinHandle},
    time::Duration,
};

// Keep the established preference key so existing user settings remain active.
pub(super) const PREFERENCE: &str = "nullwave.plugin.rustAnalyzer.enabled";
const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_DOCUMENT_BYTES: usize = 16 * 1024 * 1024;
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Language {
    Rust,
    Go,
    Python,
}

impl Language {
    pub(super) fn for_path(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "rs" => Some(Self::Rust),
            "go" => Some(Self::Go),
            "py" | "pyi" => Some(Self::Python),
            _ => None,
        }
    }

    fn language_id(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Go => "go",
            Self::Python => "python",
        }
    }

    fn display_name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Go => "Go",
            Self::Python => "Python",
        }
    }

    fn server_name(self) -> &'static str {
        match self {
            Self::Rust => "rust-analyzer",
            Self::Go => "gopls",
            Self::Python => "Python",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Disabled,
    WaitingForRequest,
    Starting(Language),
    Running(Language),
    Failed(String),
}

impl Status {
    pub(super) fn label(&self) -> String {
        match self {
            Self::Disabled => "已关闭".into(),
            Self::WaitingForRequest => "已启用，首次跳转时启动".into(),
            Self::Starting(language) => {
                format!("正在启动 {} 语言服务器…", language.server_name())
            }
            Self::Running(language) => {
                format!("{} 语言服务器运行中", language.server_name())
            }
            Self::Failed(error) => format!("启动失败 · {error}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Definition {
    pub path: PathBuf,
    pub line: usize,
    pub character: usize,
}

enum WorkerCommand {
    Definition {
        path: PathBuf,
        text: String,
        line: usize,
        character: usize,
        reply: async_channel::Sender<Result<Option<Definition>, String>>,
    },
    Stop,
}

pub(super) struct Controller {
    enabled: bool,
    root: Option<PathBuf>,
    language: Option<Language>,
    generation: u64,
    sender: Option<Sender<WorkerCommand>>,
    status: Status,
}

impl Controller {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            root: None,
            language: None,
            generation: 0,
            sender: None,
            status: if enabled {
                Status::WaitingForRequest
            } else {
                Status::Disabled
            },
        }
    }

    pub(super) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn status(&self) -> &Status {
        &self.status
    }

    pub(super) fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        self.stop_worker();
        self.status = if enabled {
            Status::WaitingForRequest
        } else {
            Status::Disabled
        };
    }

    pub(super) fn deactivate_project(&mut self) {
        self.stop_worker();
        self.status = if self.enabled {
            Status::WaitingForRequest
        } else {
            Status::Disabled
        };
    }

    pub(super) fn activate(
        &mut self,
        root: &Path,
        language: Language,
    ) -> Option<(u64, async_channel::Receiver<Status>)> {
        if !self.enabled {
            return None;
        }
        if self.root.as_deref() == Some(root)
            && self.language == Some(language)
            && self.sender.is_some()
            && matches!(self.status, Status::Starting(_) | Status::Running(_))
        {
            return None;
        }

        self.stop_worker();
        self.generation = self.generation.wrapping_add(1);
        self.status = Status::Starting(language);
        self.root = Some(root.to_owned());
        self.language = Some(language);

        let (sender, commands) = mpsc::channel();
        let (events, event_receiver) = async_channel::unbounded();
        let root = root.to_owned();
        let generation = self.generation;
        let worker_name = format!("nullwave-{}", language.server_name());
        let spawned = thread::Builder::new()
            .name(worker_name)
            .spawn(move || {
                if let Err(error) = run_worker(root, language, commands, events.clone()) {
                    let _ = events.try_send(Status::Failed(error.to_string()));
                }
            });

        match spawned {
            Ok(_) => {
                self.sender = Some(sender);
                Some((generation, event_receiver))
            }
            Err(error) => {
                self.sender = None;
                self.status = Status::Failed(format!("无法创建语言服务器线程 · {error}"));
                None
            }
        }
    }

    pub(super) fn apply_status(&mut self, generation: u64, status: Status) -> bool {
        if generation != self.generation || !self.enabled {
            return false;
        }
        if matches!(status, Status::Failed(_)) {
            self.sender = None;
        }
        self.status = status;
        true
    }

    pub(super) fn definition(
        &self,
        path: PathBuf,
        text: String,
        line: usize,
        character: usize,
    ) -> Result<async_channel::Receiver<Result<Option<Definition>, String>>, String> {
        if !self.enabled {
            return Err("请先在设置的插件页面启用语言服务器".into());
        }
        let sender = self.sender.as_ref().ok_or_else(|| self.status.label())?;
        let (reply, receiver) = async_channel::bounded(1);
        sender
            .send(WorkerCommand::Definition {
                path,
                text,
                line,
                character,
                reply,
            })
            .map_err(|_| "语言服务器已停止，请重新启用语言服务器".to_owned())?;
        Ok(receiver)
    }

    fn stop_worker(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(WorkerCommand::Stop);
        }
        self.root = None;
        self.language = None;
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

fn run_worker(
    root: PathBuf,
    language: Language,
    commands: Receiver<WorkerCommand>,
    events: async_channel::Sender<Status>,
) -> Result<()> {
    let root = root.canonicalize().context("无法解析项目目录")?;
    ensure!(root.is_dir(), "项目路径不是目录");
    let mut pending = VecDeque::new();
    let Some(mut session) = Session::start(&root, language, &commands, &mut pending)? else {
        return Ok(());
    };
    let _ = events.try_send(Status::Running(language));
    let mut next_id = 2;

    loop {
        let command = match pending.pop_front() {
            Some(command) => command,
            None => match commands.recv() {
                Ok(command) => command,
                Err(_) => break,
            },
        };
        match command {
            WorkerCommand::Stop => {
                session.stop();
                break;
            }
            WorkerCommand::Definition {
                path,
                text,
                line,
                character,
                reply,
            } => {
                let result = session.definition(
                    &root,
                    language,
                    path,
                    text,
                    line,
                    character,
                    next_id,
                    &commands,
                    &mut pending,
                );
                next_id = next_id.wrapping_add(1);
                let result = result.map_err(|error| error.to_string());
                let failed = result.as_ref().err().cloned();
                let _ = reply.try_send(result);
                if let Some(error) = failed {
                    return Err(anyhow::anyhow!(error));
                }
            }
        }
    }
    Ok(())
}

struct Session {
    child: Child,
    input: ChildStdin,
    incoming: Receiver<Value>,
    reader: Option<JoinHandle<()>>,
}

impl Session {
    fn start(
        root: &Path,
        language: Language,
        commands: &Receiver<WorkerCommand>,
        pending: &mut VecDeque<WorkerCommand>,
    ) -> Result<Option<Self>> {
        let server = find_server(language)?;
        let mut child = ProcessCommand::new(&server.executable)
            .args(&server.arguments)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("无法启动 {}", server.executable.display()))?;
        let input = child
            .stdin
            .take()
            .context("无法连接语言服务器输入")?;
        let output = child
            .stdout
            .take()
            .context("无法连接语言服务器输出")?;
        let (incoming_sender, incoming) = mpsc::channel();
        let reader = match thread::Builder::new()
            .name(format!("nullwave-{}-output", language.server_name()))
            .spawn(move || {
                let mut output = BufReader::new(output);
                while let Ok(message) = read_frame(&mut output) {
                    if message.get("method").is_some() && message.get("id").is_none() {
                        continue;
                    }
                    if incoming_sender.send(message).is_err() {
                        break;
                    }
                }
            }) {
            Ok(reader) => reader,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error).context("无法创建语言服务器输出读取线程");
            }
        };
        let mut session = Self {
            child,
            input,
            incoming,
            reader: Some(reader),
        };

        let root_uri = file_uri(root)?;
        let response = session.request(
            1,
            "initialize",
            json!({
                "processId": std::process::id(),
                "rootUri": root_uri,
                "rootPath": root.to_string_lossy(),
                "workspaceFolders": [{"uri": root_uri, "name": root.file_name().unwrap_or_default().to_string_lossy()}],
                "capabilities": {
                    "workspace": {"configuration": true, "workspaceFolders": true},
                    "textDocument": {"definition": {"linkSupport": true}}
                },
                "trace": "off"
            }),
            commands,
            pending,
        )?;
        if response.is_none() {
            session.stop();
            return Ok(None);
        }
        write_frame(
            &mut session.input,
            &json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}),
        )?;
        Ok(Some(session))
    }

    fn request(
        &mut self,
        id: u64,
        method: &str,
        params: Value,
        commands: &Receiver<WorkerCommand>,
        pending: &mut VecDeque<WorkerCommand>,
    ) -> Result<Option<Value>> {
        write_frame(
            &mut self.input,
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        )?;
        wait_response(
            &mut self.child,
            &mut self.input,
            &self.incoming,
            id,
            commands,
            pending,
        )
    }

    fn definition(
        &mut self,
        root: &Path,
        language: Language,
        path: PathBuf,
        text: String,
        line: usize,
        character: usize,
        id: u64,
        commands: &Receiver<WorkerCommand>,
        pending: &mut VecDeque<WorkerCommand>,
    ) -> Result<Option<Definition>> {
        let source = checked_document_path(root, &path, &text, line)?;
        let uri = file_uri(&source)?;
        write_frame(
            &mut self.input,
            &json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didOpen",
                "params": {
                    "textDocument": {
                        "uri": uri,
                        "languageId": language.language_id(),
                        "version": 1,
                        "text": text
                    }
                }
            }),
        )?;
        let response = self.request(
            id,
            "textDocument/definition",
            json!({
                "textDocument": {"uri": uri},
                "position": {"line": line - 1, "character": character}
            }),
            commands,
            pending,
        );
        let close_result = write_frame(
            &mut self.input,
            &json!({
                "jsonrpc": "2.0",
                "method": "textDocument/didClose",
                "params": {"textDocument": {"uri": uri}}
            }),
        );
        let response = response?;
        close_result?;
        let Some(response) = response else {
            bail!("{} 语言服务器已关闭", language.display_name())
        };
        let Some(mut definition) = parse_definition(&response)? else {
            return Ok(None);
        };
        let target = definition
            .path
            .canonicalize()
            .context("定义目标文件不存在")?;
        ensure!(
            target.starts_with(root),
            "定义位于项目目录之外，文件浏览器无法打开"
        );
        ensure!(target.is_file(), "定义目标不是普通文件");
        definition.path = target
            .strip_prefix(root)
            .context("定义目标不在项目目录内")?
            .to_owned();
        definition.line = definition.line.saturating_add(1);
        definition.character = definition.character.saturating_add(1);
        Ok(Some(definition))
    }

    fn stop(&mut self) {
        let _ = write_frame(
            &mut self.input,
            &json!({"jsonrpc": "2.0", "id": u64::MAX, "method": "shutdown", "params": null}),
        );
        let _ = write_frame(
            &mut self.input,
            &json!({"jsonrpc": "2.0", "method": "exit", "params": null}),
        );
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

fn wait_response(
    child: &mut Child,
    input: &mut ChildStdin,
    incoming: &Receiver<Value>,
    id: u64,
    commands: &Receiver<WorkerCommand>,
    pending: &mut VecDeque<WorkerCommand>,
) -> Result<Option<Value>> {
    let start = std::time::Instant::now();
    loop {
        match commands.try_recv() {
            Ok(WorkerCommand::Stop) => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(None);
            }
            Ok(command) => pending.push_back(command),
            Err(TryRecvError::Disconnected) => {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(None);
            }
            Err(TryRecvError::Empty) => {}
        }
        ensure!(
            start.elapsed() <= RESPONSE_TIMEOUT,
            "语言服务器请求超时"
        );
        match incoming.recv_timeout(Duration::from_millis(40)) {
            Ok(message) => {
                if message.get("method").is_some() {
                    if let Some(request_id) = message.get("id") {
                        let result = if message["method"] == "workspace/configuration" {
                            let count = message["params"]["items"].as_array().map_or(0, Vec::len);
                            Value::Array(vec![Value::Null; count])
                        } else {
                            Value::Null
                        };
                        write_frame(
                            input,
                            &json!({"jsonrpc": "2.0", "id": request_id, "result": result}),
                        )?;
                    }
                    continue;
                }
                if message.get("id") != Some(&json!(id)) {
                    continue;
                }
                if let Some(error) = message.get("error") {
                    bail!("语言服务器返回错误 · {error}");
                }
                return Ok(Some(message.get("result").cloned().unwrap_or(Value::Null)));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(status) = child.try_wait()? {
                    bail!("语言服务器已退出，状态 {status}");
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                bail!("语言服务器已关闭输出通道");
            }
        }
    }
}

struct ServerCommand {
    executable: PathBuf,
    arguments: Vec<OsString>,
}

fn find_server(language: Language) -> Result<ServerCommand> {
    let override_name = match language {
        Language::Rust => "RUST_ANALYZER_PATH",
        Language::Go => "GOPLS_PATH",
        Language::Python => "PYTHON_LSP_PATH",
    };
    let mut candidates = Vec::new();
    if let Some(path) = env::var_os(override_name) {
        let arguments = if language == Language::Python
            && Path::new(&path)
                .file_name()
                .is_some_and(|name| name == "pylsp")
        {
            Vec::new()
        } else {
            server_arguments(language)
        };
        candidates.push(ServerCommand {
            executable: PathBuf::from(path),
            arguments,
        });
    }

    let binary_names: &[&str] = match language {
        Language::Rust => &["rust-analyzer"],
        Language::Go => &["gopls"],
        Language::Python => &[
            "basedpyright-langserver",
            "pyright-langserver",
            "pylsp",
        ],
    };
    if let Some(paths) = env::var_os("PATH") {
        let directories = env::split_paths(&paths).collect::<Vec<_>>();
        for name in binary_names {
            for directory in &directories {
                let arguments = if language == Language::Python && *name == "pylsp" {
                    Vec::new()
                } else {
                    server_arguments(language)
                };
                candidates.push(ServerCommand {
                    executable: directory.join(name),
                    arguments,
                });
            }
        }
    }
    if let Some(home) = env::var_os("HOME") {
        let home = PathBuf::from(home);
        let extra = match language {
            Language::Rust => vec![(home.join(".cargo/bin/rust-analyzer"), server_arguments(language))],
            Language::Go => vec![(home.join("go/bin/gopls"), server_arguments(language))],
            Language::Python => vec![
                (home.join(".local/bin/basedpyright-langserver"), server_arguments(language)),
                (home.join(".local/bin/pyright-langserver"), server_arguments(language)),
                (home.join(".local/bin/pylsp"), Vec::new()),
            ],
        };
        candidates.extend(extra.into_iter().map(|(executable, arguments)| ServerCommand {
            executable,
            arguments,
        }));
    }
    candidates.extend(
        ["/opt/homebrew/bin", "/usr/local/bin"]
            .into_iter()
            .flat_map(|directory| {
                binary_names.iter().map(move |name| {
                    let arguments = if language == Language::Python && *name == "pylsp" {
                        Vec::new()
                    } else {
                        server_arguments(language)
                    };
                    ServerCommand {
                        executable: PathBuf::from(directory).join(name),
                        arguments,
                    }
                })
            }),
    );

    candidates
        .into_iter()
        .find_map(|mut candidate| {
            candidate.executable = candidate.executable.canonicalize().ok()?;
            candidate.executable.is_file().then_some(candidate)
        })
        .ok_or_else(|| anyhow::anyhow!(missing_server_message(language)))
}

fn server_arguments(language: Language) -> Vec<OsString> {
    match language {
        Language::Rust => Vec::new(),
        Language::Go => vec![OsString::from("serve")],
        Language::Python => vec![OsString::from("--stdio")],
    }
}

fn missing_server_message(language: Language) -> String {
    match language {
        Language::Rust => {
            "未找到 rust-analyzer。可运行 `rustup component add rust-analyzer`，或设置 RUST_ANALYZER_PATH。".into()
        }
        Language::Go => {
            "未找到 gopls。可运行 `go install golang.org/x/tools/gopls@latest`，或设置 GOPLS_PATH。".into()
        }
        Language::Python => {
            "未找到 Python 语言服务器。可运行 `pipx install python-lsp-server` 或 `npm install -g pyright`，也可设置 PYTHON_LSP_PATH。".into()
        }
    }
}

fn file_uri(path: &Path) -> Result<String> {
    reqwest::Url::from_file_path(path)
        .map(|url| url.to_string())
        .map_err(|_| anyhow::anyhow!("无法将文件路径转换为 LSP URI"))
}

fn checked_document_path(root: &Path, path: &Path, text: &str, line: usize) -> Result<PathBuf> {
    ensure!(
        text.len() <= MAX_DOCUMENT_BYTES,
        "文件超过 LSP 16 MiB 文档上限"
    );
    ensure!(line > 0, "跳转行号无效");
    ensure!(
        path.components()
            .all(|component| matches!(component, Component::Normal(_))),
        "语言服务器只允许访问项目内相对路径"
    );
    let root = root.canonicalize().context("无法解析项目目录")?;
    let source = root.join(path).canonicalize().context("当前文件已不存在")?;
    ensure!(source.starts_with(root), "当前文件不在项目目录内");
    ensure!(source.is_file(), "当前文件不是普通文件");
    Ok(source)
}

fn parse_definition(value: &Value) -> Result<Option<Definition>> {
    let value = match value {
        Value::Null => return Ok(None),
        Value::Array(locations) => match locations.first() {
            Some(location) => location,
            None => return Ok(None),
        },
        location => location,
    };
    let uri = value
        .get("uri")
        .or_else(|| value.get("targetUri"))
        .and_then(Value::as_str)
        .context("LSP 定义缺少文件 URI")?;
    let path = reqwest::Url::parse(uri)
        .context("LSP 返回了无效 URI")?
        .to_file_path()
        .map_err(|_| anyhow::anyhow!("LSP 定义不是本地文件"))?;
    let range = value
        .get("targetSelectionRange")
        .or_else(|| value.get("range"))
        .or_else(|| value.get("targetRange"))
        .context("LSP 定义缺少位置范围")?;
    let start = range.get("start").context("LSP 定义缺少起始位置")?;
    let line = start["line"]
        .as_u64()
        .and_then(|line| usize::try_from(line).ok())
        .context("LSP 返回了无效行号")?;
    let character = start["character"]
        .as_u64()
        .and_then(|character| usize::try_from(character).ok())
        .context("LSP 返回了无效列号")?;
    Ok(Some(Definition {
        path,
        line,
        character,
    }))
}

pub(super) fn position_at_utf16_offset(text: &str, offset: usize) -> (usize, usize) {
    text.encode_utf16()
        .take(offset)
        .fold((0, 0), |(line, character), unit| {
            if unit == b'\n' as u16 {
                (line.saturating_add(1), 0)
            } else {
                (line, character.saturating_add(1))
            }
        })
}

fn read_frame<R: BufRead>(reader: &mut R) -> Result<Value> {
    let mut length = None;
    let mut header_size = 0usize;
    loop {
        let line = read_header_line(reader, 8192usize.saturating_sub(header_size))?;
        header_size = header_size.saturating_add(line.len());
        if line == b"\r\n" || line == b"\n" {
            break;
        }
        let separator = line.iter().position(|byte| *byte == b':');
        if let Some(separator) = separator
            && line[..separator].eq_ignore_ascii_case(b"content-length")
        {
            let value = std::str::from_utf8(&line[separator + 1..])?.trim();
            length = Some(value.parse::<usize>().context("LSP 消息长度无效")?);
        }
    }
    let length = length.context("LSP 消息缺少 Content-Length")?;
    ensure!(length <= MAX_MESSAGE_BYTES, "LSP 消息超过 32 MiB 上限");
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body).context("LSP 消息 JSON 无效")?)
}

fn read_header_line<R: BufRead>(reader: &mut R, maximum: usize) -> Result<Vec<u8>> {
    let mut line = Vec::new();
    loop {
        let (count, terminated) = {
            let available = reader.fill_buf()?;
            ensure!(!available.is_empty(), "语言服务器输出意外结束");
            let count = available
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(available.len(), |index| index + 1);
            ensure!(
                line.len().saturating_add(count) <= maximum,
                "LSP 消息头超过 8 KiB"
            );
            line.extend_from_slice(&available[..count]);
            (
                count,
                available.get(count.saturating_sub(1)) == Some(&b'\n'),
            )
        };
        reader.consume(count);
        if terminated {
            return Ok(line);
        }
    }
}

fn write_frame<W: Write>(writer: &mut W, value: &Value) -> Result<()> {
    let body = serde_json::to_vec(value)?;
    ensure!(body.len() <= MAX_MESSAGE_BYTES, "LSP 请求超过 32 MiB 上限");
    write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
    writer.write_all(&body)?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Language, MAX_DOCUMENT_BYTES, MAX_MESSAGE_BYTES, checked_document_path, parse_definition,
        position_at_utf16_offset, read_frame, server_arguments, write_frame,
    };
    use serde_json::json;
    use std::{io::Cursor, path::Path};

    #[test]
    fn source_extensions_select_supported_languages() {
        assert_eq!(Language::for_path(Path::new("src/lib.rs")), Some(Language::Rust));
        assert_eq!(Language::for_path(Path::new("cmd/main.go")), Some(Language::Go));
        assert_eq!(Language::for_path(Path::new("src/app.py")), Some(Language::Python));
        assert_eq!(Language::for_path(Path::new("src/types.PYI")), Some(Language::Python));
        assert_eq!(Language::for_path(Path::new("README.md")), None);
    }

    #[test]
    fn language_servers_use_their_stdio_startup_arguments() {
        assert!(server_arguments(Language::Rust).is_empty());
        assert_eq!(server_arguments(Language::Go), ["serve"]);
        assert_eq!(server_arguments(Language::Python), ["--stdio"]);
    }

    #[test]
    fn utf16_offsets_follow_lsp_line_and_character_positions() {
        let source = "a😀\nβx";

        assert_eq!(position_at_utf16_offset(source, 3), (0, 3));
        assert_eq!(position_at_utf16_offset(source, 5), (1, 1));
        assert_eq!(position_at_utf16_offset(source, usize::MAX), (1, 2));
    }

    #[test]
    fn definition_parser_accepts_location_links_and_uses_selection_range() {
        let response = json!([{
            "targetUri": "file:///tmp/project/src/lib.rs",
            "targetRange": {"start": {"line": 4, "character": 0}},
            "targetSelectionRange": {"start": {"line": 5, "character": 7}}
        }]);

        let definition = parse_definition(&response).unwrap().unwrap();
        assert_eq!(definition.path.to_string_lossy(), "/tmp/project/src/lib.rs");
        assert_eq!((definition.line, definition.character), (5, 7));
    }

    #[test]
    fn definition_parser_returns_none_when_server_has_no_match() {
        assert!(
            parse_definition(&serde_json::Value::Null)
                .unwrap()
                .is_none()
        );
        assert!(parse_definition(&json!([])).unwrap().is_none());
    }

    #[test]
    fn definition_parser_rejects_malformed_locations() {
        assert!(parse_definition(&json!({"uri": "file:///tmp/a.rs"})).is_err());
    }

    #[test]
    fn lsp_frames_round_trip_json_with_content_length() {
        let value = json!({"jsonrpc": "2.0", "id": 9, "result": {"ok": true}});
        let mut bytes = Vec::new();

        write_frame(&mut bytes, &value).unwrap();
        assert_eq!(read_frame(&mut Cursor::new(bytes)).unwrap(), value);
    }

    #[test]
    fn lsp_frames_reject_oversized_payloads_before_allocating() {
        let bytes = format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE_BYTES + 1);

        assert!(read_frame(&mut Cursor::new(bytes)).is_err());
    }

    #[test]
    fn lsp_frames_reject_unterminated_oversized_headers() {
        let bytes = vec![b'x'; 8193];

        assert!(read_frame(&mut Cursor::new(bytes)).is_err());
    }

    #[test]
    fn document_paths_reject_traversal_and_symlinks_leaving_the_project() {
        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.rs"), "fn secret() {}\n").unwrap();
        std::fs::create_dir(project.path().join("src")).unwrap();
        std::fs::write(project.path().join("src/lib.rs"), "fn local() {}\n").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret.rs"),
            project.path().join("src/external.rs"),
        )
        .unwrap();

        assert!(checked_document_path(project.path(), Path::new("../secret.rs"), "", 1).is_err());
        assert!(
            checked_document_path(project.path(), Path::new("src/external.rs"), "", 1).is_err()
        );
        assert!(checked_document_path(project.path(), Path::new("src/lib.rs"), "", 0).is_err());
        assert!(checked_document_path(project.path(), Path::new("src/lib.rs"), "", 1).is_ok());
    }

    #[test]
    fn document_path_validation_enforces_the_lsp_payload_limit() {
        let project = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join("lib.rs"), "fn local() {}\n").unwrap();
        let text = "x".repeat(MAX_DOCUMENT_BYTES + 1);

        assert!(checked_document_path(project.path(), Path::new("lib.rs"), &text, 1).is_err());
    }
}
