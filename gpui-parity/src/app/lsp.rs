use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    env,
    ffi::OsString,
    io::{BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Child, ChildStdin, Command as ProcessCommand, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

// Keep the established preference key so existing user settings remain active.
pub(super) const PREFERENCE: &str = "nullwave.plugin.rustAnalyzer.enabled";
pub(super) const GO_PREFERENCE: &str = "nullwave.plugin.gopls.enabled";
pub(super) const PYTHON_PREFERENCE: &str = "nullwave.plugin.pythonLsp.enabled";
const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;
const MAX_DOCUMENT_BYTES: usize = 16 * 1024 * 1024;
const MAX_REFERENCE_RESULTS: usize = 500;
const MAX_STDERR_BYTES: usize = 8 * 1024;
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Language {
    Rust,
    Go,
    Python,
}

impl Language {
    pub(super) const ALL: [Self; 3] = [Self::Rust, Self::Go, Self::Python];

    fn index(self) -> usize {
        match self {
            Self::Rust => 0,
            Self::Go => 1,
            Self::Python => 2,
        }
    }

    pub(super) fn preference(self) -> &'static str {
        match self {
            Self::Rust => PREFERENCE,
            Self::Go => GO_PREFERENCE,
            Self::Python => PYTHON_PREFERENCE,
        }
    }

    pub(super) fn display_name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Go => "Go",
            Self::Python => "Python",
        }
    }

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
    pub end_line: usize,
    pub end_character: usize,
}

enum WorkerCommand {
    Definition {
        path: PathBuf,
        text: String,
        line: usize,
        character: usize,
        reply: async_channel::Sender<Result<Option<Definition>, String>>,
    },
    References {
        path: PathBuf,
        text: String,
        line: usize,
        character: usize,
        reply: async_channel::Sender<Result<Vec<Definition>, String>>,
    },
    Stop,
}

pub(super) struct Controller {
    enabled: [bool; 3],
    root: Option<PathBuf>,
    language: Option<Language>,
    generation: u64,
    sender: Option<Sender<WorkerCommand>>,
    status: Status,
}

impl Controller {
    pub(super) fn new(enabled: [bool; 3]) -> Self {
        Self {
            enabled,
            root: None,
            language: None,
            generation: 0,
            sender: None,
            status: if enabled.iter().any(|enabled| *enabled) {
                Status::WaitingForRequest
            } else {
                Status::Disabled
            },
        }
    }

    pub(super) fn enabled(&self, language: Language) -> bool {
        self.enabled[language.index()]
    }

    pub(super) fn status(&self, language: Language) -> Status {
        if !self.enabled(language) {
            Status::Disabled
        } else if self.language == Some(language) {
            self.status.clone()
        } else {
            Status::WaitingForRequest
        }
    }

    pub(super) fn set_enabled(&mut self, language: Language, enabled: bool) {
        let index = language.index();
        if self.enabled[index] == enabled {
            return;
        }
        self.enabled[index] = enabled;
        if self.language == Some(language) {
            self.stop_worker();
            self.status = if enabled {
                Status::WaitingForRequest
            } else {
                Status::Disabled
            };
        }
    }

    pub(super) fn deactivate_project(&mut self) {
        let language = self.language;
        self.stop_worker();
        self.status = if language.is_some_and(|language| self.enabled(language)) {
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
        if !self.enabled(language) {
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
        let spawned = thread::Builder::new().name(worker_name).spawn(move || {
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
        if generation != self.generation
            || !self.language.is_some_and(|language| self.enabled(language))
        {
            return false;
        }
        if matches!(status, Status::Failed(_)) {
            self.sender = None;
        }
        self.status = status;
        true
    }

    pub(super) fn restart(&mut self, root: &Path, language: Language) {
        self.stop_worker();
        self.root = None;
        self.language = None;
        self.status = if self.enabled(language) {
            Status::WaitingForRequest
        } else {
            Status::Disabled
        };
        if self.enabled(language) {
            self.root = Some(root.to_owned());
            self.language = Some(language);
        }
    }

    pub(super) fn fail_active(&mut self, root: &Path, language: Language, error: String) {
        if self.root.as_deref() != Some(root) || self.language != Some(language) {
            return;
        }
        self.stop_worker();
        self.root = Some(root.to_owned());
        self.language = Some(language);
        self.status = if self.enabled(language) {
            Status::Failed(error)
        } else {
            Status::Disabled
        };
    }

    pub(super) fn definition(
        &mut self,
        language: Language,
        path: PathBuf,
        text: String,
        line: usize,
        character: usize,
    ) -> Result<async_channel::Receiver<Result<Option<Definition>, String>>, String> {
        if !self.enabled(language) {
            return Err("请先在设置的插件页面启用语言服务器".into());
        }
        if self.language != Some(language) || self.sender.is_none() {
            return Err(self.status(language).label());
        }
        let sender = self.sender.as_ref().expect("worker checked above");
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

    pub(super) fn references(
        &mut self,
        language: Language,
        path: PathBuf,
        text: String,
        line: usize,
        character: usize,
    ) -> Result<async_channel::Receiver<Result<Vec<Definition>, String>>, String> {
        if !self.enabled(language) {
            return Err("请先在设置的插件页面启用语言服务器".into());
        }
        if self.language != Some(language) || self.sender.is_none() {
            return Err(self.status(language).label());
        }
        let sender = self.sender.as_ref().expect("worker checked above");
        let (reply, receiver) = async_channel::bounded(1);
        sender
            .send(WorkerCommand::References {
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
    let mut session = match Session::start(&root, language, &commands, &mut pending) {
        Ok(Some(session)) => session,
        Ok(None) => return Ok(()),
        Err(error) => {
            fail_pending(&mut pending, &commands, error.to_string());
            return Err(error);
        }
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
                    fail_pending(&mut pending, &commands, error.clone());
                    return Err(anyhow::anyhow!(error));
                }
            }
            WorkerCommand::References {
                path,
                text,
                line,
                character,
                reply,
            } => {
                let result = session.references(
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
                    fail_pending(&mut pending, &commands, error.clone());
                    return Err(anyhow::anyhow!(error));
                }
            }
        }
    }
    Ok(())
}

fn fail_pending(
    pending: &mut VecDeque<WorkerCommand>,
    commands: &Receiver<WorkerCommand>,
    error: String,
) {
    while let Ok(command) = commands.try_recv() {
        pending.push_back(command);
    }
    while let Some(command) = pending.pop_front() {
        match command {
            WorkerCommand::Definition { reply, .. } => {
                let _ = reply.try_send(Err(error.clone()));
            }
            WorkerCommand::References { reply, .. } => {
                let _ = reply.try_send(Err(error.clone()));
            }
            WorkerCommand::Stop => {}
        }
    }
}

struct Session {
    child: Child,
    input: ChildStdin,
    incoming: Receiver<Value>,
    reader: Option<JoinHandle<()>>,
    stderr_reader: Option<JoinHandle<()>>,
    stderr: Arc<Mutex<Vec<u8>>>,
}

impl Session {
    fn start(
        root: &Path,
        language: Language,
        commands: &Receiver<WorkerCommand>,
        pending: &mut VecDeque<WorkerCommand>,
    ) -> Result<Option<Self>> {
        let server = find_server(language)?;
        let mut command = ProcessCommand::new(&server.executable);
        if language == Language::Go {
            // Finder can launch the app without the shell's Go toolchain path.
            // gopls itself is discoverable in ~/go/bin, but needs "go" to create views.
            command.env("PATH", go_toolchain_path()?);
        }
        let mut child = command
            .args(&server.arguments)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("无法启动 {}", server.executable.display()))?;
        let input = child.stdin.take().context("无法连接语言服务器输入")?;
        let output = child.stdout.take().context("无法连接语言服务器输出")?;
        let error_output = child.stderr.take().context("无法连接语言服务器错误输出")?;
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
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let stderr_capture = stderr.clone();
        let stderr_reader = match thread::Builder::new()
            .name(format!("nullwave-{}-errors", language.server_name()))
            .spawn(move || {
                let mut output = error_output;
                let mut chunk = [0u8; 2048];
                loop {
                    match output.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => {
                            if let Ok(mut captured) = stderr_capture.lock()
                                && captured.len() < MAX_STDERR_BYTES
                            {
                                let remaining = MAX_STDERR_BYTES - captured.len();
                                captured.extend_from_slice(&chunk[..count.min(remaining)]);
                            }
                        }
                    }
                }
            }) {
            Ok(reader) => reader,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(error).context("无法创建语言服务器错误输出读取线程");
            }
        };
        let mut session = Self {
            child,
            input,
            incoming,
            reader: Some(reader),
            stderr_reader: Some(stderr_reader),
            stderr,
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
                    "textDocument": {
                        "definition": {"linkSupport": true},
                        "references": {"dynamicRegistration": false}
                    }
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
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        write_frame(&mut self.input, &request)?;
        wait_response(
            &mut self.child,
            &mut self.input,
            &self.incoming,
            &self.stderr,
            &request,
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
        let response = self.document_request(
            root,
            language,
            path,
            text,
            line,
            character,
            "textDocument/definition",
            id,
            commands,
            pending,
        )?;
        let Some(response) = response else {
            bail!("{} 语言服务器已关闭", language.display_name())
        };
        let Some(mut definition) = parse_definition(&response)? else {
            return Ok(None);
        };
        definition.path = definition_path(root, &definition.path)?;
        definition.line = definition.line.saturating_add(1);
        definition.character = definition.character.saturating_add(1);
        definition.end_line = definition.end_line.saturating_add(1);
        definition.end_character = definition.end_character.saturating_add(1);
        Ok(Some(definition))
    }

    fn references(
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
    ) -> Result<Vec<Definition>> {
        let response = self.document_request(
            root,
            language,
            path,
            text,
            line,
            character,
            "textDocument/references",
            id,
            commands,
            pending,
        )?;
        let Some(response) = response else {
            bail!("{} 语言服务器已关闭", language.display_name())
        };
        let mut checked = checked_reference_locations(root, parse_references(&response)?)?;
        for location in &mut checked {
            location.line = location.line.saturating_add(1);
            location.character = location.character.saturating_add(1);
            location.end_line = location.end_line.saturating_add(1);
            location.end_character = location.end_character.saturating_add(1);
        }
        Ok(checked)
    }

    fn document_request(
        &mut self,
        root: &Path,
        language: Language,
        path: PathBuf,
        text: String,
        line: usize,
        character: usize,
        method: &str,
        id: u64,
        commands: &Receiver<WorkerCommand>,
        pending: &mut VecDeque<WorkerCommand>,
    ) -> Result<Option<Value>> {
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
        let mut params = json!({
            "textDocument": {"uri": uri},
            "position": {"line": line - 1, "character": character}
        });
        if method == "textDocument/references" {
            params["context"] = json!({"includeDeclaration": false});
        }
        let response = self.request(id, method, params, commands, pending);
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
        Ok(response)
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
        if let Some(reader) = self.stderr_reader.take() {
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
        if let Some(reader) = self.stderr_reader.take() {
            let _ = reader.join();
        }
    }
}

fn wait_response(
    child: &mut Child,
    input: &mut ChildStdin,
    incoming: &Receiver<Value>,
    stderr: &Arc<Mutex<Vec<u8>>>,
    request: &Value,
    commands: &Receiver<WorkerCommand>,
    pending: &mut VecDeque<WorkerCommand>,
) -> Result<Option<Value>> {
    let start = std::time::Instant::now();
    let mut retries = 0;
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
        ensure!(start.elapsed() <= RESPONSE_TIMEOUT, "语言服务器请求超时");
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
                if message.get("id") != request.get("id") {
                    continue;
                }
                if let Some(error) = message.get("error") {
                    // rust-analyzer can invalidate a snapshot while indexing.
                    // The original request is complete. Keep its document open
                    // and retry only read-only navigation within the same deadline.
                    if error["code"] == -32801
                        && matches!(
                            request["method"].as_str(),
                            Some("textDocument/definition" | "textDocument/references")
                        )
                        && retries < 3
                    {
                        retries += 1;
                        match commands.recv_timeout(Duration::from_millis(50 * retries)) {
                            Ok(WorkerCommand::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                                return Ok(None);
                            }
                            Ok(command) => pending.push_back(command),
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                        }
                        ensure!(start.elapsed() <= RESPONSE_TIMEOUT, "语言服务器请求超时");
                        write_frame(input, request)?;
                        continue;
                    }
                    bail!("语言服务器返回错误 · {error}");
                }
                return Ok(Some(message.get("result").cloned().unwrap_or(Value::Null)));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Some(status) = child.try_wait()? {
                    for _ in 0..3 {
                        if stderr.lock().is_ok_and(|output| !output.is_empty()) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(20));
                    }
                    bail!("{}", closed_output_error(Some(status), stderr));
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let status = child.try_wait()?;
                for _ in 0..3 {
                    if stderr.lock().is_ok_and(|output| !output.is_empty()) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                bail!("{}", closed_output_error(status, stderr));
            }
        }
    }
}

fn closed_output_error(
    status: Option<std::process::ExitStatus>,
    stderr: &Arc<Mutex<Vec<u8>>>,
) -> String {
    let diagnostics = stderr
        .lock()
        .map(|output| String::from_utf8_lossy(&output).into_owned())
        .unwrap_or_default()
        .chars()
        .filter(|character| !character.is_control() || matches!(character, '\n' | '\t'))
        .take(1000)
        .collect::<String>()
        .trim()
        .to_owned();
    match (status, diagnostics.is_empty()) {
        (Some(status), true) => format!("语言服务器已退出，状态 {status}"),
        (Some(status), false) => format!("语言服务器已退出，状态 {status} · {diagnostics}"),
        (None, true) => "语言服务器已关闭输出通道".into(),
        (None, false) => format!("语言服务器已关闭输出通道 · {diagnostics}"),
    }
}

struct ServerCommand {
    executable: PathBuf,
    arguments: Vec<OsString>,
}

fn go_toolchain_path() -> Result<OsString> {
    let mut dirs: Vec<_> = env::var_os("PATH")
        .iter()
        .flat_map(env::split_paths)
        .filter(|path| path.is_absolute())
        .collect();
    if let Some(root) = env::var_os("GOROOT")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        dirs.push(root.join("bin"));
    }
    for path in [
        "/usr/local/go/bin",
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
    ] {
        if !dirs.iter().any(|p| p == Path::new(path)) {
            dirs.push(path.into());
        }
    }
    ensure!(
        dirs.iter().any(|dir| dir.join("go").is_file()),
        "gopls 找不到 Go 工具链，请安装 Go 或将 go 所在目录加入 PATH"
    );
    Ok(env::join_paths(dirs)?)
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
        Language::Python => &["basedpyright-langserver", "pyright-langserver", "pylsp"],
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
            Language::Rust => vec![(
                home.join(".cargo/bin/rust-analyzer"),
                server_arguments(language),
            )],
            Language::Go => vec![(home.join("go/bin/gopls"), server_arguments(language))],
            Language::Python => vec![
                (
                    home.join(".local/bin/basedpyright-langserver"),
                    server_arguments(language),
                ),
                (
                    home.join(".local/bin/pyright-langserver"),
                    server_arguments(language),
                ),
                (home.join(".local/bin/pylsp"), Vec::new()),
            ],
        };
        candidates.extend(
            extra
                .into_iter()
                .map(|(executable, arguments)| ServerCommand {
                    executable,
                    arguments,
                }),
        );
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

    if let Some(candidate) = candidates
        .into_iter()
        .find_map(|mut candidate| canonical_candidate(language, &mut candidate))
    {
        return Ok(candidate);
    }
    if let Some(candidate) = rustup_server_candidate(language) {
        return Ok(candidate);
    }
    Err(anyhow::anyhow!(missing_server_message(language)))
}

fn canonical_candidate(language: Language, candidate: &mut ServerCommand) -> Option<ServerCommand> {
    candidate.executable = candidate.executable.canonicalize().ok()?;
    if !candidate.executable.is_file()
        || (language == Language::Rust
            && candidate
                .executable
                .file_name()
                .is_some_and(|name| name == "rustup"))
    {
        return None;
    }
    Some(ServerCommand {
        executable: candidate.executable.clone(),
        arguments: candidate.arguments.clone(),
    })
}

/// `~/.cargo/bin/rust-analyzer` can be a rustup proxy. Canonicalizing that
/// proxy points to the `rustup` executable, which accepts no LSP messages and
/// prints its CLI usage. Ask rustup for the installed component's real path.
fn rustup_server_candidate(language: Language) -> Option<ServerCommand> {
    if language != Language::Rust {
        return None;
    }
    let mut rustup_paths = Vec::new();
    if let Some(paths) = env::var_os("PATH") {
        rustup_paths.extend(env::split_paths(&paths).map(|directory| directory.join("rustup")));
    }
    if let Some(home) = env::var_os("HOME") {
        rustup_paths.push(PathBuf::from(home).join(".cargo/bin/rustup"));
    }
    rustup_paths.extend([
        PathBuf::from("/opt/homebrew/bin/rustup"),
        PathBuf::from("/usr/local/bin/rustup"),
    ]);

    // A project override can select a toolchain without the optional component.
    let mut tried = std::collections::HashSet::new();
    for rustup in rustup_paths {
        let Ok(rustup) = rustup.canonicalize() else {
            continue;
        };
        if !rustup.is_file() || rustup.file_name().is_some_and(|name| name != "rustup") {
            continue;
        }
        if !tried.insert(rustup.clone()) {
            continue;
        }
        for args in [
            &["which", "rust-analyzer"][..],
            &["which", "--toolchain", "stable", "rust-analyzer"],
        ] {
            let Ok(output) = ProcessCommand::new(&rustup)
                .args(args)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
            else {
                continue;
            };
            if !output.status.success() || output.stdout.len() > 8192 {
                continue;
            }
            let Ok(path) = std::str::from_utf8(&output.stdout) else {
                continue;
            };
            let executable = PathBuf::from(path.trim());
            let Ok(executable) = executable.canonicalize() else {
                continue;
            };
            if executable.is_file()
                && executable
                    .file_name()
                    .is_some_and(|name| name == "rust-analyzer")
            {
                return Some(ServerCommand {
                    executable,
                    arguments: Vec::new(),
                });
            }
        }
    }
    None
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

// Keep local paths relative so that every project operation still goes through
// the directory descriptor checks. An external source is only a read-only target.
fn definition_path(root: &Path, path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "定义目标不是本地绝对路径");
    let target = path.canonicalize().context("定义目标文件不存在")?;
    ensure!(target.is_file(), "定义目标不是普通文件");
    if let Ok(relative) = target.strip_prefix(root) {
        super::files::validate(relative)?;
        return Ok(relative.to_owned());
    }
    ensure!(!path.starts_with(root), "项目链接不能指向目录外的文件");
    super::files::library_file(&target)?;
    Ok(target)
}

fn checked_document_path(root: &Path, path: &Path, text: &str, line: usize) -> Result<PathBuf> {
    ensure!(
        text.len() <= MAX_DOCUMENT_BYTES,
        "文件超过 LSP 16 MiB 文档上限"
    );
    ensure!(line > 0, "跳转行号无效");
    if path.is_absolute() {
        super::files::library_file(path)?;
        return Ok(path.to_owned());
    }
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

fn checked_reference_locations(root: &Path, locations: Vec<Definition>) -> Result<Vec<Definition>> {
    let root = root.canonicalize().context("无法解析项目目录")?;
    let mut checked = Vec::with_capacity(locations.len());
    for mut location in locations {
        let Ok(target) = location.path.canonicalize() else {
            continue;
        };
        if !target.starts_with(&root) || !target.is_file() {
            continue;
        }
        let Ok(relative) = target.strip_prefix(&root) else {
            continue;
        };
        location.path = relative.to_owned();
        checked.push(location);
    }
    Ok(checked)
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
    parse_location(value).map(Some)
}

fn parse_references(value: &Value) -> Result<Vec<Definition>> {
    let Value::Array(locations) = value else {
        if value.is_null() {
            return Ok(Vec::new());
        }
        bail!("LSP 引用响应格式无效")
    };
    locations
        .iter()
        .take(MAX_REFERENCE_RESULTS)
        .map(parse_location)
        .collect()
}

fn parse_location(value: &Value) -> Result<Definition> {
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
    let (end_line, end_character) =
        range
            .get("end")
            .map_or((line, character.saturating_add(1)), |end| {
                (
                    end["line"]
                        .as_u64()
                        .and_then(|line| usize::try_from(line).ok())
                        .unwrap_or(line),
                    end["character"]
                        .as_u64()
                        .and_then(|character| usize::try_from(character).ok())
                        .unwrap_or(character.saturating_add(1)),
                )
            });
    Ok(Definition {
        path,
        line,
        character,
        end_line,
        end_character,
    })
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

pub(super) fn utf16_offset_at_position(text: &str, line: usize, character: usize) -> usize {
    // NSTextView selection ranges and LSP positions both use UTF-16 code units.
    let mut row = 0;
    let mut column = 0;
    let mut offset = 0;
    for scalar in text.chars() {
        let width = scalar.len_utf16();
        if row == line {
            if matches!(scalar, '\r' | '\n') || column + width > character {
                break;
            }
            column += width;
        } else if scalar == '\n' {
            row += 1;
        }
        offset += width;
    }
    offset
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
        Controller, Definition, Language, MAX_DOCUMENT_BYTES, MAX_MESSAGE_BYTES,
        MAX_REFERENCE_RESULTS, PREFERENCE, Status, canonical_candidate, checked_document_path,
        checked_reference_locations, parse_definition, parse_references, position_at_utf16_offset,
        read_frame, server_arguments, utf16_offset_at_position, write_frame,
    };
    use serde_json::json;
    use std::{
        io::Cursor,
        os::unix::fs::symlink,
        path::Path,
        sync::{Arc, Mutex},
    };

    #[test]
    fn source_extensions_select_supported_languages() {
        assert_eq!(
            Language::for_path(Path::new("src/lib.rs")),
            Some(Language::Rust)
        );
        assert_eq!(
            Language::for_path(Path::new("cmd/main.go")),
            Some(Language::Go)
        );
        assert_eq!(
            Language::for_path(Path::new("src/app.py")),
            Some(Language::Python)
        );
        assert_eq!(
            Language::for_path(Path::new("src/types.PYI")),
            Some(Language::Python)
        );
        assert_eq!(Language::for_path(Path::new("README.md")), None);
        assert_eq!(Language::Rust.preference(), PREFERENCE);
        assert_eq!(Language::Go.preference(), "nullwave.plugin.gopls.enabled");
        assert_eq!(
            Language::Python.preference(),
            "nullwave.plugin.pythonLsp.enabled"
        );
    }

    #[test]
    fn language_server_preferences_are_independent() {
        let mut controller = Controller::new([true, false, true]);
        assert!(controller.enabled(Language::Rust));
        assert!(!controller.enabled(Language::Go));
        assert!(controller.enabled(Language::Python));
        assert_eq!(controller.status(Language::Rust), Status::WaitingForRequest);
        assert_eq!(controller.status(Language::Go), Status::Disabled);

        controller.set_enabled(Language::Go, true);
        controller.set_enabled(Language::Rust, false);
        assert!(!controller.enabled(Language::Rust));
        assert!(controller.enabled(Language::Go));
        assert!(controller.enabled(Language::Python));
        assert_eq!(controller.status(Language::Rust), Status::Disabled);
        assert_eq!(controller.status(Language::Go), Status::WaitingForRequest);
        assert_eq!(
            controller.status(Language::Python),
            Status::WaitingForRequest
        );
    }

    #[test]
    fn closed_output_error_includes_bounded_server_diagnostics() {
        let stderr = Arc::new(Mutex::new(b"startup failed\n\x1b[31m".to_vec()));
        let message = super::closed_output_error(None, &stderr);
        assert!(message.contains("startup failed"));
        assert!(!message.contains('\u{1b}'));
        assert_eq!(
            stderr.lock().unwrap().len(),
            b"startup failed\n\x1b[31m".len()
        );
    }

    #[test]
    fn language_servers_use_their_stdio_startup_arguments() {
        assert!(server_arguments(Language::Rust).is_empty());
        assert_eq!(server_arguments(Language::Go), ["serve"]);
        assert_eq!(server_arguments(Language::Python), ["--stdio"]);
    }

    #[test]
    fn rustup_proxy_is_not_accepted_as_the_rust_analyzer_server() {
        let directory = tempfile::tempdir().unwrap();
        let rustup = directory.path().join("rustup");
        std::fs::write(&rustup, b"proxy").unwrap();
        let proxy = directory.path().join("rust-analyzer");
        symlink(&rustup, &proxy).unwrap();
        let mut candidate = super::ServerCommand {
            executable: proxy,
            arguments: Vec::new(),
        };
        assert!(canonical_candidate(Language::Rust, &mut candidate).is_none());

        let analyzer = directory.path().join("real-rust-analyzer");
        std::fs::write(&analyzer, b"server").unwrap();
        let mut candidate = super::ServerCommand {
            executable: analyzer,
            arguments: Vec::new(),
        };
        assert!(canonical_candidate(Language::Rust, &mut candidate).is_some());
    }

    #[test]
    fn utf16_offsets_follow_lsp_line_and_character_positions() {
        let source = "a😀\nβx";

        assert_eq!(position_at_utf16_offset(source, 3), (0, 3));
        assert_eq!(position_at_utf16_offset(source, 5), (1, 1));
        assert_eq!(position_at_utf16_offset(source, usize::MAX), (1, 2));
        assert_eq!(utf16_offset_at_position(source, 1, 1), 5);
        assert_eq!(utf16_offset_at_position(source, 0, 2), 1);
        assert_eq!(utf16_offset_at_position("中\r\nab", 0, 20), 1);
        for offset in [0, 1, 3, 4, 5, 6] {
            let (row, col) = position_at_utf16_offset(source, offset);
            assert_eq!(utf16_offset_at_position(source, row, col), offset);
        }
        assert_eq!(utf16_offset_at_position(source, 1, usize::MAX), 6);
    }

    #[test]
    fn definition_parser_accepts_location_links_and_uses_selection_range() {
        let response = json!([{
            "targetUri": "file:///tmp/project/src/lib.rs",
            "targetRange": {"start": {"line": 4, "character": 0}},
            "targetSelectionRange": {
                "start": {"line": 5, "character": 7},
                "end": {"line": 5, "character": 14}
            }
        }]);

        let definition = parse_definition(&response).unwrap().unwrap();
        assert_eq!(definition.path.to_string_lossy(), "/tmp/project/src/lib.rs");
        assert_eq!((definition.line, definition.character), (5, 7));
        assert_eq!((definition.end_line, definition.end_character), (5, 14));
    }

    #[test]
    fn references_parser_keeps_locations_and_limits_result_count() {
        let location = json!({
            "uri": "file:///tmp/project/src/lib.rs",
            "range": {
                "start": {"line": 2, "character": 4},
                "end": {"line": 2, "character": 9}
            }
        });
        let references = parse_references(&json!([location.clone(), location])).unwrap();
        assert_eq!(references.len(), 2);
        assert_eq!((references[0].line, references[0].character), (2, 4));
        assert_eq!(
            (references[0].end_line, references[0].end_character),
            (2, 9)
        );

        let many = vec![
            json!({
                "uri": "file:///tmp/project/src/lib.rs",
                "range": {
                    "start": {"line": 0, "character": 0},
                    "end": {"line": 0, "character": 1}
                }
            });
            MAX_REFERENCE_RESULTS + 1
        ];
        assert_eq!(
            parse_references(&json!(many)).unwrap().len(),
            MAX_REFERENCE_RESULTS
        );
        assert!(parse_references(&json!({"uri": "file:///tmp/a.rs"})).is_err());
    }

    #[test]
    #[ignore = "requires installed gopls and Go"]
    fn gopls_resolves_a_definition_in_a_nested_module() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let module = root.join("service");
        std::fs::create_dir(&module)?;
        std::fs::write(
            module.join("go.mod"),
            "module example.org/service\n\ngo 1.21\n",
        )?;
        let source = "package main\nfunc main() { target() }\n";
        std::fs::write(module.join("main.go"), source)?;
        std::fs::write(module.join("target.go"), "package main\nfunc target() {}\n")?;
        let (_tx, rx) = std::sync::mpsc::channel();
        let mut pending = std::collections::VecDeque::new();
        let mut server = super::Session::start(&root, Language::Go, &rx, &mut pending)?.unwrap();
        let target = server
            .definition(
                &root,
                Language::Go,
                "service/main.go".into(),
                source.into(),
                2,
                15,
                2,
                &rx,
                &mut pending,
            )?
            .expect("gopls should resolve target");
        assert_eq!(target.path, Path::new("service/target.go"));
        assert_eq!((target.line, target.character), (2, 6));
        let references = server.references(
            &root,
            Language::Go,
            target.path,
            "package main\nfunc target() {}\n".into(),
            2,
            6,
            3,
            &rx,
            &mut pending,
        )?;
        assert!(
            references
                .iter()
                .any(|r| r.path == Path::new("service/main.go") && r.line == 2)
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires installed rust-analyzer and Cargo"]
    fn rust_analyzer_resolves_a_local_dependency_outside_the_workspace() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let base = temp.path().canonicalize()?;
        let root = base.join("app");
        let lib = base.join("some_dep");
        for dir in [&root, &lib] {
            std::fs::create_dir_all(dir.join("src"))?;
        }
        std::fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='app'\nversion='0.1.0'\nedition='2021'\n[dependencies]\nsome_dep={path='../some_dep'}\n",
        )?;
        std::fs::write(
            lib.join("Cargo.toml"),
            "[package]\nname='some_dep'\nversion='0.1.0'\nedition='2021'\n",
        )?;
        let source = "fn main() { some_dep::target(); }\n";
        std::fs::write(root.join("src/main.rs"), source)?;
        std::fs::write(lib.join("src/lib.rs"), "// 测试\npub fn target() {}\n")?;
        let (_tx, rx) = std::sync::mpsc::channel();
        let mut pending = std::collections::VecDeque::new();
        let mut server = super::Session::start(&root, Language::Rust, &rx, &mut pending)?.unwrap();
        for id in 2..42 {
            let target = server.definition(
                &root,
                Language::Rust,
                "src/main.rs".into(),
                source.into(),
                1,
                23,
                id,
                &rx,
                &mut pending,
            )?;
            if let Some(target) = target {
                assert_eq!(target.path, lib.join("src/lib.rs"));
                assert_eq!((target.line, target.character), (2, 8));
                let doc = crate::app::files::library_preview(&target.path, &|| false)?;
                assert!(doc.is_library());
                assert_eq!(doc.line(target.line - 1), "pub fn target() {}");
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        anyhow::bail!("rust-analyzer did not resolve the local dependency")
    }

    #[test]
    fn library_target_is_read_only_and_can_be_used_for_subsequent_navigation() {
        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let source = outside.path().join("api.rs");
        std::fs::write(&source, "pub fn api() {}").unwrap();
        let target = super::definition_path(&root, &source).unwrap();
        assert!(target.is_absolute());
        assert!(checked_document_path(&root, &target, "pub fn api() {}", 1).is_ok());
        symlink(&source, root.join("escape.rs")).unwrap();
        assert!(super::definition_path(&root, &root.join("escape.rs")).is_err());
        let unrelated = outside.path().join("credentials.txt");
        std::fs::write(&unrelated, "unrelated").unwrap();
        assert!(super::definition_path(&root, &unrelated).is_err());
        std::fs::write(root.join("in.rs"), "fn main() {}").unwrap();
        assert_eq!(
            super::definition_path(&root, &root.join("in.rs")).unwrap(),
            Path::new("in.rs")
        );
    }

    #[test]
    fn references_reject_paths_outside_the_project_and_symlink_escapes() {
        let project = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join("local.rs"), "fn local() {}\n").unwrap();
        std::fs::write(outside.path().join("external.rs"), "fn external() {}\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            outside.path().join("external.rs"),
            project.path().join("escape.rs"),
        )
        .unwrap();
        let location = |path: &Path| Definition {
            path: path.to_owned(),
            line: 0,
            character: 0,
            end_line: 0,
            end_character: 1,
        };
        let mut locations = vec![
            location(&project.path().join("local.rs")),
            location(&outside.path().join("external.rs")),
        ];
        #[cfg(unix)]
        locations.push(location(&project.path().join("escape.rs")));

        let checked = checked_reference_locations(project.path(), locations).unwrap();
        assert_eq!(checked.len(), 1);
        assert_eq!(checked[0].path, Path::new("local.rs"));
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
