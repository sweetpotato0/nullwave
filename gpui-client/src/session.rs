//! Rust runtime for the GPUI client.
//!
//! The module deliberately keeps the UI boundary message based. Codex's app-server
//! stream is read on a dedicated thread and normalized into [`RuntimeEvent`] values.
//! PTY output follows the same rule, with a vt100 screen snapshot available for a
//! renderer that does not need to understand ANSI escape sequences.

use anyhow::{anyhow, Context, Result};
use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// A compact row returned by `thread/list` and `thread/resume`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThreadSummary {
    pub id: String,
    pub title: String,
    pub cwd: Option<PathBuf>,
    pub model: Option<String>,
    pub cli_version: Option<String>,
    pub updated_at: Option<String>,
    pub created_at: Option<String>,
    pub rollout_path: Option<PathBuf>,
    pub raw: Value,
}

impl ThreadSummary {
    pub fn updated_label(&self)->String{
        let Some(value)=self.updated_at.as_deref() else{return String::new()};
        let ts=value.parse::<i64>().ok().or_else(||value.parse::<jiff::Timestamp>().ok().map(|t|t.as_second()));
        ts.filter(|t|*t>=0).and_then(|t|std::time::UNIX_EPOCH.checked_add(Duration::from_secs(t as u64))).map(crate::views::elapsed).unwrap_or_default()
    }
    fn from_value(value: &Value) -> Option<Self> {
        let id = value.get("id")?.as_str()?.to_owned();
        Some(Self {
            id,
            title: value
                .get("name")
                .or_else(|| value.get("title")).filter(|v|v.as_str().is_some_and(|s|!s.is_empty())).or_else(||value.get("preview"))
                .and_then(Value::as_str)
                .unwrap_or("Codex 会话")
                .to_owned(),
            cwd: value
                .get("cwd")
                .and_then(Value::as_str)
                .map(PathBuf::from),
            model: value
                .get("model")
                .or_else(|| value.get("modelProvider"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            cli_version: value
                .get("cliVersion")
                .or_else(|| value.get("cli_version"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            updated_at: value
                .get("updatedAt")
                .or_else(|| value.get("updated_at")).and_then(|v|v.as_str().map(str::to_owned).or_else(||v.as_i64().map(|x|x.to_string()))),
            created_at: value
                .get("createdAt")
                .or_else(|| value.get("created_at"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            rollout_path: value
                .get("rolloutPath")
                .or_else(|| value.get("rollout_path"))
                .and_then(Value::as_str)
                .map(PathBuf::from),
            raw: value.clone(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsageSnapshot {
    pub total: u64,
    pub input: Option<u64>,
    pub cached_input: Option<u64>,
    pub cache_write_input: Option<u64>,
    pub output: Option<u64>,
    pub reasoning_output: Option<u64>,
    pub context_window: Option<u64>,
    pub model: Option<String>,
    pub raw: Value,
}

impl UsageSnapshot {
    fn from_report(report: &Value, model: Option<String>) -> Option<Self> {
        let fields = report.get("total").unwrap_or(report);
        Some(Self {
            total: number(fields, &["totalTokens", "total_tokens"] )?,
            input: number(fields, &["inputTokens", "input_tokens"]),
            cached_input: number(fields, &["cachedInputTokens", "cached_input_tokens"]),
            cache_write_input: number(fields, &["cacheWriteInputTokens", "cache_write_input_tokens"]),
            output: number(fields, &["outputTokens", "output_tokens"]),
            reasoning_output: number(fields, &["reasoningOutputTokens", "reasoning_output_tokens"]),
            context_window: number(report, &["modelContextWindow", "model_context_window"]),
            model,
            raw: report.clone(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ApprovalRequest {
    pub rpc_id: Value,
    pub method: String,
    pub thread_id: Option<String>,
    pub turn_id: Option<String>,
    pub title: String,
    pub detail: String,
    pub params: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemEvent {
    pub turn_id: Option<String>,
    pub item_id: Option<String>,
    pub item_type: Option<String>,
    pub status: Option<String>,
    pub raw: Value,
}

/// Events consumed by the GPUI application.
#[derive(Clone, Debug, PartialEq)]
pub enum RuntimeEvent {
    Ready { raw: Value },
    History(Vec<ThreadSummary>),
    ThreadOpened(ThreadSummary),
    Status { status: String, raw: Value },
    AssistantDelta { turn_id: String, item_id: String, text: String },
    Message { turn_id: Option<String>, role: String, item_id: String, text: String, raw: Value },
    ItemStarted(ItemEvent),
    ItemUpdated(ItemEvent),
    ItemCompleted(ItemEvent),
    ToolOutput { turn_id: String, item_id: String, text: String, raw: Value },
    Approval(ApprovalRequest),
    ApprovalResolved { request_id: Value },
    Usage(UsageSnapshot),
    TurnStarted { turn_id: String, raw: Value },
    TurnCompleted { turn_id: String, status: Option<String>, raw: Value },
    Response { id: u64, method: String, result: Option<Value>, error: Option<String> },
    Error(String),
    Stderr(String),
    Closed { code: Option<i32> },
}

#[derive(Clone)]
struct Inner {
    write_tx: Sender<Vec<u8>>,
    events: Sender<RuntimeEvent>,
    requests: Arc<Mutex<HashMap<u64, String>>>,
    next_id: Arc<AtomicU64>,
    closed: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    active_thread: Arc<Mutex<Option<String>>>,
}

/// A non-blocking Codex app-server client.
///
/// All methods only enqueue a JSON-RPC request. The reader thread publishes
/// responses and notifications through [`poll`] or [`recv_timeout`].
#[derive(Clone)]
pub struct CodexSession {
    inner: Inner,
    events: Arc<Mutex<Receiver<RuntimeEvent>>>,
    pub project: PathBuf,
}

impl CodexSession {
    pub fn open(project: impl AsRef<Path>, codex_path: Option<impl AsRef<Path>>) -> Result<Self> {
        let project = project.as_ref().canonicalize().context("项目目录无法读取")?;
        if !project.is_dir() {
            return Err(anyhow!("项目路径不是目录: {}", project.display()));
        }
        let executable = codex_path
            .map(|path| path.as_ref().to_owned())
            .or_else(find_codex)
            .ok_or_else(|| anyhow!("未找到 Codex CLI"))?;
        let mut command = Command::new(&executable);
        command
            .args(["app-server", "--stdio"])
            .current_dir(&project)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .with_context(|| format!("无法启动 Codex: {}", executable.display()))?;
        let stdin = child.stdin.take().context("Codex stdin 不可用")?;
        let stdout = child.stdout.take().context("Codex stdout 不可用")?;
        let stderr = child.stderr.take().context("Codex stderr 不可用")?;
        let (tx, rx) = mpsc::channel();
        let (write_tx, write_rx) = mpsc::channel();
        spawn_json_writer(stdin, write_rx, tx.clone());
        let inner = Inner {
            write_tx,
            events: tx.clone(),
            requests: Arc::new(Mutex::new(HashMap::new())),
            next_id: Arc::new(AtomicU64::new(1)),
            closed: Arc::new(AtomicBool::new(false)),
            child: Arc::new(Mutex::new(Some(child))),
            active_thread: Arc::new(Mutex::new(None)),
        };
        spawn_protocol_reader(stdout, inner.clone());
        spawn_stderr_reader(stderr, tx.clone());
        let wait_inner = inner.clone();
        thread::Builder::new()
            .name("nullwave-codex-wait".into())
            .spawn(move || {
                let status = loop {
                    let result = wait_inner.child.lock().ok().and_then(|mut child| {
                        child.as_mut().map(|child| child.try_wait())
                    });
                    match result {
                        Some(Ok(Some(status))) => break Some(status.code()),
                        Some(Ok(None)) => thread::sleep(Duration::from_millis(20)),
                        Some(Err(_)) | None => break None,
                    }
                };
                if !wait_inner.closed.swap(true, Ordering::SeqCst) {
                    let _ = wait_inner.events.send(RuntimeEvent::Closed { code: status.flatten() });
                }
            })?;
        let session = Self { inner, events: Arc::new(Mutex::new(rx)), project };
        session.initialize()?;
        Ok(session)
    }

    pub fn initialize(&self) -> Result<u64> {
        self.request(
            "initialize",
            json!({
                "clientInfo": {"name": "nullwave-gpui", "title": "Nullwave", "version": env!("CARGO_PKG_VERSION")},
                "capabilities": {"experimentalApi": true}
            }),
        )
    }

    pub fn start_thread(&self, approval_policy: &str, sandbox: &str) -> Result<u64> {
        self.request(
            "thread/start",
            json!({"cwd": self.project, "approvalPolicy": approval_policy, "approvalsReviewer": "user", "sandbox": sandbox}),
        )
    }

    pub fn resume_thread(&self, thread_id: &str, approval_policy: &str, sandbox: &str) -> Result<u64> {
        self.request(
            "thread/resume",
            json!({"threadId": thread_id, "cwd": self.project, "approvalPolicy": approval_policy, "approvalsReviewer": "user", "sandbox": sandbox}),
        )
    }

    pub fn list_threads(&self, limit: u64, cursor: Option<&str>) -> Result<u64> {
        let mut params = json!({
            "cwd": self.project,
            "sortKey": "updated_at",
            "limit": limit,
            "modelProviders": [],
            "sourceKinds": ["appServer", "cli", "vscode", "exec"]
        });
        if let Some(cursor) = cursor {
            params["cursor"] = Value::String(cursor.to_owned());
        }
        self.request("thread/list", params)
    }

    pub fn list_turns(&self, thread_id: &str, limit: u64, cursor: Option<&str>) -> Result<u64> {
        let mut params = json!({"threadId": thread_id, "itemsView": "full", "sortDirection": "desc", "limit": limit});
        if let Some(cursor) = cursor {
            params["cursor"] = Value::String(cursor.to_owned());
        }
        self.request("thread/turns/list", params)
    }

    pub fn read_thread(&self, thread_id: &str, include_turns: bool) -> Result<u64> {
        self.request("thread/read", json!({"threadId": thread_id, "includeTurns": include_turns}))
    }

    pub fn send_message(&self, thread_id: &str, text: &str, skills: &[(&str, &str)], mentions: &[(&str, &str)]) -> Result<u64> {
        let mut input = vec![json!({"type": "text", "text": text, "text_elements": []})];
        input.extend(skills.iter().map(|(name, path)| json!({"type": "skill", "name": name, "path": path})));
        input.extend(mentions.iter().map(|(name, path)| json!({"type": "mention", "name": name, "path": path})));
        self.request("turn/start", json!({"threadId": thread_id, "clientUserMessageId": uuid_id(), "input": input}))
    }

    pub fn compact_thread(&self, thread: &str) -> Result<u64> {
        self.request("thread/compact/start", json!({"threadId": thread}))
    }
    pub fn list_models(&self) -> Result<u64> {
        self.request("model/list", json!({}))
    }

    pub fn start_review(&self, thread_id: &str) -> Result<u64> {
        self.request("review/start", json!({"threadId": thread_id, "target": {"type": "uncommittedChanges"}, "delivery": "inline"}))
    }

    pub fn cancel(&self, thread_id: &str, turn_id: &str) -> Result<u64> {
        self.request("turn/interrupt", json!({"threadId": thread_id, "turnId": turn_id}))
    }

    pub fn update_settings(&self, thread_id: &str, settings: Value) -> Result<u64> {
        let mut params = settings;
        if !params.is_object() {
            params = Value::Object(Map::new());
        }
        params["threadId"] = Value::String(thread_id.to_owned());
        self.request("thread/settings/update", params)
    }

    pub fn respond_approval(&self, request: &ApprovalRequest, allow: bool) -> Result<()> {
        let result = if request.method == "item/permissions/requestApproval" {
            json!({"permissions": if allow { request.params.get("permissions").cloned().unwrap_or_else(|| json!({})) } else { json!({}) }, "scope": "turn"})
        } else {
            json!({"decision": if allow { "accept" } else { "decline" }})
        };
        self.write_packet(json!({"id": request.rpc_id, "result": result}))
    }

    pub fn poll(&self) -> Vec<RuntimeEvent> {
        let Ok(receiver) = self.events.lock() else { return Vec::new() };
        let mut values = Vec::new();
        while let Ok(event) = receiver.try_recv() { values.push(event); }
        values
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Option<RuntimeEvent>> {
        let receiver = self.events.lock().map_err(|_| anyhow!("事件接收器已损坏"))?;
        match receiver.recv_timeout(timeout) {
            Ok(event) => Ok(Some(event)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Ok(Some(RuntimeEvent::Closed { code: None })),
        }
    }

    pub fn close(&self) {
        if self.inner.closed.swap(true, Ordering::SeqCst) { return; }
        if let Ok(mut child) = self.inner.child.lock() {
            if let Some(child) = child.as_mut() { let _ = child.kill(); }
        }
    }

    fn request(&self, method: &str, params: Value) -> Result<u64> {
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        self.inner.requests.lock().map_err(|_| anyhow!("请求表已损坏"))?.insert(id, method.to_owned());
        self.write_packet(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        Ok(id)
    }

    fn write_packet(&self, packet: Value) -> Result<()> {
        if self.inner.closed.load(Ordering::SeqCst) { return Err(anyhow!("Codex 会话已关闭")); }
        let mut data = serde_json::to_vec(&packet)?;
        data.push(b'\n');
        self.inner.write_tx.send(data).map_err(|_| anyhow!("Codex stdin 已关闭"))?;
        Ok(())
    }
}

fn spawn_protocol_reader(stdout: impl Read + Send + 'static, inner: Inner) {
    let _ = thread::Builder::new().name("nullwave-codex-reader".into()).spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            match line {
                Ok(line) if !line.trim().is_empty() => match serde_json::from_str::<Value>(&line) {
                    Ok(packet) => handle_packet(&inner, packet),
                    Err(error) => { let _ = inner.events.send(RuntimeEvent::Error(format!("Codex 返回了无效 JSON: {error}"))); }
                },
                Ok(_) => {}
                Err(error) => { let _ = inner.events.send(RuntimeEvent::Error(error.to_string())); break; }
            }
        }
    });
}

fn spawn_stderr_reader(stderr: impl Read + Send + 'static, events: Sender<RuntimeEvent>) {
    let _ = thread::Builder::new().name("nullwave-codex-stderr".into()).spawn(move || {
        let reader = BufReader::new(stderr);
        for line in reader.lines().map_while(std::result::Result::ok) {
            if !line.trim().is_empty() { let _ = events.send(RuntimeEvent::Stderr(line)); }
        }
    });
}

fn handle_packet(inner: &Inner, packet: Value) {
    if let Some(method) = packet.get("method").and_then(Value::as_str) {
        if let Some(id) = packet.get("id") {
            handle_server_request(inner, id.clone(), method, packet.get("params").cloned().unwrap_or_else(|| json!({})));
        } else {
            handle_notification(inner, method, packet.get("params").cloned().unwrap_or_else(|| json!({})));
        }
        return;
    }
    let Some(id) = packet.get("id").and_then(Value::as_u64) else { return };
    let method = inner.requests.lock().ok().and_then(|mut requests| requests.remove(&id)).unwrap_or_default();
    let error = packet.get("error").and_then(|value| value.get("message")).and_then(Value::as_str).map(str::to_owned);
    let result = packet.get("result").cloned();
    if method == "initialize" && error.is_none() {
        let _ = write_inner(inner, json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
        let _ = inner.events.send(RuntimeEvent::Ready { raw: result.clone().unwrap_or(Value::Null) });
    }
    if method == "thread/list" && error.is_none() {
        let rows = result.as_ref().and_then(|value| value.get("data")).and_then(Value::as_array)
            .map(|rows| rows.iter().filter_map(ThreadSummary::from_value).collect()).unwrap_or_default();
        let _ = inner.events.send(RuntimeEvent::History(rows));
    }
    if method == "thread/start" || method == "thread/resume" {
        if let Some(summary) = result.as_ref().and_then(|value| value.get("thread")).and_then(ThreadSummary::from_value) {
            if let Ok(mut active) = inner.active_thread.lock() { *active = Some(summary.id.clone()); }
            let _ = inner.events.send(RuntimeEvent::ThreadOpened(summary));
        }
    }
    let _ = inner.events.send(RuntimeEvent::Response { id, method, result, error });
}

fn handle_server_request(inner: &Inner, rpc_id: Value, method: &str, params: Value) {
    let allowed = matches!(method, "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" | "item/permissions/requestApproval");
    if allowed {
        let title = match method {
            "item/commandExecution/requestApproval" => "允许执行命令？",
            "item/fileChange/requestApproval" => "允许修改文件？",
            _ => "授予本轮额外权限？",
        };
        let detail = approval_detail(&params);
        let request = ApprovalRequest { rpc_id, method: method.to_owned(), thread_id: string_field(&params, "threadId"), turn_id: string_field(&params, "turnId"), title: title.to_owned(), detail, params };
        let _ = inner.events.send(RuntimeEvent::Approval(request));
    } else {
        let _ = write_inner(inner, json!({"jsonrpc": "2.0", "id": rpc_id, "error": {"code": -32601, "message": format!("Unsupported client request: {method}")}}));
        let _ = inner.events.send(RuntimeEvent::Error(format!("Codex 请求未支持: {method}")));
    }
}

fn handle_notification(inner: &Inner, method: &str, params: Value) {
    if let Some(thread_id) = params.get("threadId").and_then(Value::as_str) {
        if let Ok(active) = inner.active_thread.lock() {
            if active.as_deref().is_some_and(|current| current != thread_id) { return; }
        }
    }
    let turn_id = params.get("turnId").or_else(|| params.get("turn").and_then(|turn| turn.get("id"))).and_then(Value::as_str).map(str::to_owned);
    match method {
        "thread/status/changed" => {
            let status = params.get("status").and_then(|value| value.get("type")).and_then(Value::as_str).unwrap_or("unknown").to_owned();
            let _ = inner.events.send(RuntimeEvent::Status { status, raw: params });
        }
        "thread/name/updated" => {
            let _ = inner.events.send(RuntimeEvent::Message { turn_id, role: "system".into(), item_id: "thread-name".into(), text: string_field(&params, "threadName").unwrap_or_default(), raw: params });
        }
        "thread/tokenUsage/updated" => {
            if let Some(snapshot) = params.get("tokenUsage").and_then(|report| UsageSnapshot::from_report(report, None)) { let _ = inner.events.send(RuntimeEvent::Usage(snapshot)); }
        }
        "turn/started" => if let Some(turn_id) = turn_id { let _ = inner.events.send(RuntimeEvent::TurnStarted { turn_id, raw: params }); }
        "turn/completed" => if let Some(turn_id) = turn_id { let status = params.get("turn").and_then(|turn| turn.get("status")).and_then(Value::as_str).map(str::to_owned); let _ = inner.events.send(RuntimeEvent::TurnCompleted { turn_id, status, raw: params }); }
        "item/agentMessage/delta" | "item/plan/delta" => {
            if let (Some(turn_id), Some(item_id), Some(text)) = (turn_id, string_field(&params, "itemId"), string_field(&params, "delta")) { let _ = inner.events.send(RuntimeEvent::AssistantDelta { turn_id, item_id, text }); }
        }
        "item/commandExecution/outputDelta" | "item/fileChange/outputDelta" | "item/mcpToolCall/progress" => {
            if let (Some(turn_id), Some(item_id), Some(text)) = (turn_id, string_field(&params, "itemId"), params.get("delta").or_else(|| params.get("message")).and_then(Value::as_str).map(str::to_owned)) { let _ = inner.events.send(RuntimeEvent::ToolOutput { turn_id, item_id, text, raw: params }); }
        }
        "item/started" => if let Some(item) = params.get("item") { let _ = inner.events.send(RuntimeEvent::ItemStarted(item_event(turn_id, item))); }
        "item/updated" => if let Some(item) = params.get("item") { let _ = inner.events.send(RuntimeEvent::ItemUpdated(item_event(turn_id, item))); }
        "item/completed" => if let Some(item) = params.get("item") { let _ = inner.events.send(RuntimeEvent::ItemCompleted(item_event(turn_id, item))); }
        "serverRequest/resolved" => if let Some(request_id) = params.get("requestId") { let _ = inner.events.send(RuntimeEvent::ApprovalResolved { request_id: request_id.clone() }); }
        "error" => if let Some(message) = params.get("error").and_then(|error| error.get("message")).and_then(Value::as_str) { let _ = inner.events.send(RuntimeEvent::Error(message.to_owned())); }
        _ => {}
    }
}

fn item_event(turn_id: Option<String>, item: &Value) -> ItemEvent {
    ItemEvent { turn_id, item_id: string_field(item, "id"), item_type: string_field(item, "type"), status: string_field(item, "status"), raw: item.clone() }
}

fn approval_detail(params: &Value) -> String {
    ["command", "cwd", "reason", "grantRoot", "environmentId"]
        .iter().filter_map(|key| string_field(params, key).map(|value| format!("{key} · {value}")))
        .chain(["permissions", "additionalPermissions", "networkApprovalContext"].iter().filter_map(|key| params.get(*key).filter(|value| !value.is_null()).map(|value| format!("{key} · {value}"))))
        .collect::<Vec<_>>().join("\n")
}

fn string_field(value: &Value, key: &str) -> Option<String> { value.get(key).and_then(Value::as_str).map(str::to_owned) }
fn number(value: &Value, keys: &[&str]) -> Option<u64> { keys.iter().find_map(|key| value.get(*key).and_then(Value::as_u64)) }
fn write_inner(inner: &Inner, packet: Value) -> Result<()> {
    let mut data = serde_json::to_vec(&packet)?; data.push(b'\n');
    inner.write_tx.send(data).map_err(|_| anyhow!("Codex stdin 已关闭"))
}

fn spawn_json_writer(mut stdin: ChildStdin, writes: Receiver<Vec<u8>>, events: Sender<RuntimeEvent>) {
    let _ = thread::Builder::new().name("nullwave-codex-writer".into()).spawn(move || {
        for data in writes {
            if let Err(error) = stdin.write_all(&data).and_then(|_| stdin.flush()) {
                let _ = events.send(RuntimeEvent::Error(format!("Codex 写入失败: {error}")));
                break;
            }
        }
    });
}
fn uuid_id() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("{stamp:032x}")
}
fn find_codex() -> Option<PathBuf> {
    if let Some(configured) = std::env::var_os("WORKBENCH_CODEX_BIN") { let path = PathBuf::from(configured); if path.is_file() { return Some(path); } }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join("codex")).find(|path| path.is_file())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalKind { Shell, CodexCli, ClaudeCode }

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalSize { pub rows: u16, pub cols: u16, pub pixel_width: u16, pub pixel_height: u16 }

impl Default for TerminalSize { fn default() -> Self { Self { rows: 40, cols: 120, pixel_width: 0, pixel_height: 0 } } }

#[derive(Clone, Debug, PartialEq)]
pub enum TerminalEvent { Output(Vec<u8>), ScreenChanged, Exited(Option<i32>), Error(String) }

struct TerminalInner {
    write_tx: Sender<Vec<u8>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    parser: Mutex<vt100::Parser>,
    events: Sender<TerminalEvent>,
    closed: AtomicBool,
    child: Mutex<Option<Box<dyn portable_pty::Child + Send>>>,
}

/// A PTY-backed CLI session. Reads and ANSI parsing happen away from the UI thread.
#[derive(Clone)]
pub struct TerminalSession {
    inner: Arc<TerminalInner>,
    events: Arc<Mutex<Receiver<TerminalEvent>>>,
}

impl TerminalSession {
    pub fn spawn(kind: TerminalKind, project: impl AsRef<Path>, executable: impl AsRef<Path>, args: &[String], size: TerminalSize) -> Result<Self> {
        let pty = native_pty_system().openpty(PtySize { rows: size.rows, cols: size.cols, pixel_width: size.pixel_width, pixel_height: size.pixel_height })?;
        let mut command = CommandBuilder::new(executable.as_ref());
        command.cwd(project.as_ref());
        command.env("TERM", "xterm-256color");
        for arg in args { command.arg(arg); }
        let child = pty.slave.spawn_command(command).context("无法启动 PTY 命令")?;
        let reader = pty.master.try_clone_reader()?;
        let writer = pty.master.take_writer()?;
        let (tx, rx) = mpsc::channel();
        let (write_tx, write_rx) = mpsc::channel();
        spawn_pty_writer(writer, write_rx, tx.clone());
        let inner = Arc::new(TerminalInner { write_tx, master: Mutex::new(pty.master), parser: Mutex::new(vt100::Parser::new(size.rows, size.cols, 2_000)), events: tx.clone(), closed: AtomicBool::new(false), child: Mutex::new(Some(child)) });
        spawn_pty_reader(reader, inner.clone());
        let wait_inner = inner.clone();
        thread::Builder::new().name(format!("nullwave-pty-{kind:?}")).spawn(move || {
            let status = loop {
                let result = wait_inner.child.lock().ok().and_then(|mut child| {
                    child.as_mut().map(|child| child.try_wait())
                });
                match result {
                    Some(Ok(Some(status))) => break Some(status.exit_code() as i32),
                    Some(Ok(None)) => thread::sleep(Duration::from_millis(20)),
                    Some(Err(_)) | None => break None,
                }
            };
            if !wait_inner.closed.swap(true, Ordering::SeqCst) { let _ = wait_inner.events.send(TerminalEvent::Exited(status)); }
        })?;
        Ok(Self { inner, events: Arc::new(Mutex::new(rx)) })
    }

    pub fn write(&self, bytes: &[u8]) -> Result<()> { self.inner.write_tx.send(bytes.to_vec()).map_err(|_| anyhow!("PTY writer 已关闭")) }
    pub fn write_text(&self, text: &str) -> Result<()> { self.write(text.as_bytes()) }
    pub fn resize(&self, size: TerminalSize) -> Result<()> { self.inner.master.lock().map_err(|_| anyhow!("PTY master 已损坏"))?.resize(PtySize { rows: size.rows, cols: size.cols, pixel_width: size.pixel_width, pixel_height: size.pixel_height })?; self.inner.parser.lock().map_err(|_| anyhow!("终端解析器已损坏"))?.screen_mut().set_size(size.rows, size.cols); Ok(()) }
    pub fn screen(&self) -> Result<vt100::Screen> { Ok(self.inner.parser.lock().map_err(|_| anyhow!("终端解析器已损坏"))?.screen().clone()) }
    pub fn poll(&self) -> Vec<TerminalEvent> { let Ok(receiver) = self.events.lock() else { return Vec::new() }; let mut values = Vec::new(); while let Ok(event) = receiver.try_recv() { values.push(event); } values }
    pub fn close(&self) { if self.inner.closed.swap(true, Ordering::SeqCst) { return; } if let Ok(mut child) = self.inner.child.lock() { if let Some(child) = child.as_mut() { let _ = child.kill(); } } }
}

fn spawn_pty_reader(mut reader: Box<dyn Read + Send>, inner: Arc<TerminalInner>) {
    let _ = thread::Builder::new().name("nullwave-pty-reader".into()).spawn(move || {
        let mut buffer = [0_u8; 16 * 1024];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    let bytes = buffer[..count].to_vec();
                    if let Ok(mut parser) = inner.parser.lock() { parser.process(&bytes); }
                    let _ = inner.events.send(TerminalEvent::Output(bytes));
                    let _ = inner.events.send(TerminalEvent::ScreenChanged);
                }
                Err(error) => { let _ = inner.events.send(TerminalEvent::Error(error.to_string())); break; }
            }
        }
    });
}

fn spawn_pty_writer(mut writer: Box<dyn Write + Send>, writes: Receiver<Vec<u8>>, events: Sender<TerminalEvent>) {
    let _ = thread::Builder::new().name("nullwave-pty-writer".into()).spawn(move || {
        for data in writes {
            if let Err(error) = writer.write_all(&data).and_then(|_| writer.flush()) {
                let _ = events.send(TerminalEvent::Error(error.to_string()));
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_thread_summary_and_usage() {
        let summary = ThreadSummary::from_value(&json!({"id": "t1", "name": "hello", "cwd": "/tmp", "updatedAt": "now"})).unwrap();
        assert_eq!(summary.id, "t1");
        assert_eq!(summary.title, "hello");
        let usage = UsageSnapshot::from_report(&json!({"total": {"totalTokens": 12}, "modelContextWindow": 100}), None).unwrap();
        assert_eq!(usage.total, 12);
        assert_eq!(usage.context_window, Some(100));
    }
}
