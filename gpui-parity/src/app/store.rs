use anyhow::{Result, ensure};
use objc2_foundation::{NSArray, NSString, NSUserDefaults};
#[cfg(test)]
use rusqlite::OptionalExtension;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Cursor, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    str::FromStr,
};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD},
};
#[cfg(test)]
use workbench_core::collaboration::model::Usage;
use workbench_core::collaboration::{
    model::{MessageType, Policy, ReviewResult, RunStatus, TaskKind, TaskStatus},
    plugin, policy, protocol,
    store::{CollaborationStore, RoomRun, RoomTaskCursor, TaskCreateInput, TaskTransitionInput},
};

// Round-trip metadata owned by other versions without attempting to interpret it.
pub type Metadata = serde_json::Map<String, Value>;

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedProject {
    pub path: PathBuf,
    pub threads: Vec<String>,
    pub selected_thread: Option<String>,
    pub terminals: Option<Vec<Tab>>,
    pub selected_terminal: Option<String>,
    pub tab_order: Option<Vec<String>>,
    pub sidebar_order: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gpui_session_groups: Vec<SessionGroup>,
    pub history_index: Option<Vec<History>>,
    pub gpui_draft: String,
    pub gpui_chats: Vec<SavedChat>,
    pub gpui_selected_chat: Option<String>,
    pub gpui_split: Option<String>,
    pub gpui_split_open: bool,
    #[serde(flatten)]
    pub metadata: Metadata,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct SessionGroup {
    pub id: uuid::Uuid,
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
    pub members: Vec<String>,
}

// Local tab identity is independent of the server's thread ID. A new tab can
// be restored before its first message, without sending a synthetic resume ID.
#[derive(Clone, Serialize, Deserialize)]
pub struct SavedChat {
    #[serde(default)]
    pub agent: super::schedule::Agent,
    pub id: String,
    pub thread: Option<String>,
    pub draft: String,
    pub title: String,
    #[serde(default)]
    pub execution_root: Option<PathBuf>,
    #[serde(default)]
    pub collaboration_run_id: Option<String>,
    #[serde(default)]
    pub collaboration_task_id: Option<String>,
    #[serde(default)]
    pub collaboration_agent_id: Option<String>,
    #[serde(default)]
    pub collaboration_workspace_mode: Option<String>,
    #[serde(default)]
    pub collaboration_file_write_mode: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Tab {
    pub id: String,
    pub tool: String,
    pub name: Option<String>,
    #[serde(flatten)]
    pub metadata: Metadata,
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct History {
    pub id: String,
    pub title: String,
    #[serde(flatten)]
    pub metadata: Metadata,
}
#[derive(Clone, Debug, Deserialize)]
pub struct RolloutActivityRow {
    pub date: f64,
    pub model: String,
    pub turn: String,
}
#[derive(Clone, Debug, Deserialize)]
pub struct RolloutUsageSample {
    pub date: f64,
    pub model: String,
    pub total: i64,
    pub input: Option<i64>,
    pub cached: Option<i64>,
    pub written: Option<i64>,
    pub output: Option<i64>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct RolloutQuotaWindow {
    pub name: String,
    pub used: f64,
    pub reset: Option<f64>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RolloutUsageEntry {
    pub id: String,
    pub activity: Vec<RolloutActivityRow>,
    pub usage: Vec<RolloutUsageSample>,
    pub quota_stamp: Option<f64>,
    pub quota: Vec<RolloutQuotaWindow>,
    pub latest_model: Option<String>,
    pub latest_effort: Option<String>,
    pub latest_total: Option<i64>,
    pub context_window: Option<i64>,
    pub last_usage: Option<RolloutUsageSample>,
    pub total_usage: Option<RolloutUsageSample>,
    pub has_gap: bool,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Shelf {
    pub projects: Vec<SavedProject>,
    pub selected_project: Option<PathBuf>,
    pub archived_projects: Option<Vec<SavedProject>>,
    #[serde(flatten)]
    pub metadata: Metadata,
}

/// Read local summaries on a background executor. An installation without a
/// Codex state database has no sessions to discover yet.
pub fn history_for_project(project: &Path, cancel: &dyn Fn() -> bool) -> Result<Vec<History>> {
    let home = std::env::var_os("CODEX_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".codex")));
    match home {
        Some(home) => read_history(&home, project, cancel),
        None => Ok(Vec::new()),
    }
}

fn read_history(home: &Path, project: &Path, cancel: &dyn Fn() -> bool) -> Result<Vec<History>> {
    ensure!(!cancel(), "已取消");
    ensure!(home.is_absolute(), "Codex 目录必须是绝对路径");
    let project = project.canonicalize()?;
    ensure!(project.is_absolute() && project.is_dir(), "项目目录不存在");
    let cwd = project
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("项目路径无效"))?;
    match home.symlink_metadata() {
        Ok(meta) => ensure!(meta.is_dir(), "Codex 目录无效"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    }
    let mut newest = None;
    for (index, entry) in std::fs::read_dir(home)?.enumerate() {
        ensure!(!cancel(), "已取消");
        ensure!(index < 4096, "Codex 目录中的文件过多");
        let entry = entry?;
        let name = entry.file_name();
        let Some(version) = name
            .to_str()
            .and_then(|s| s.strip_prefix("state_"))
            .and_then(|s| s.strip_suffix(".sqlite"))
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
        else {
            continue;
        };
        if entry.file_type()?.is_file() && newest.as_ref().is_none_or(|(n, _)| *n < version) {
            newest = Some((version, entry.path()));
        }
    }
    ensure!(!cancel(), "已取消");
    let Some((_, path)) = newest else {
        return Ok(Vec::new());
    };
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(std::time::Duration::from_millis(100))?;
    ensure!(!cancel(), "已取消");
    // Column availability varies between Codex versions. All SQL fragments
    // are constants. Bind the exact root required by chat's thread/resume.
    let schema = db.prepare("SELECT * FROM threads LIMIT 0")?;
    let columns = schema.column_names();
    let name = if columns.contains(&"name") {
        "substr(name, 1, 160)"
    } else {
        "NULL"
    };
    let preview = if columns.contains(&"preview") {
        "substr(preview, 1, 160)"
    } else {
        "NULL"
    };
    let title_column = if columns.contains(&"title") {
        "substr(title, 1, 160)"
    } else {
        "NULL"
    };
    let rollout_path = if columns.contains(&"rollout_path") {
        "rollout_path"
    } else {
        "NULL"
    };
    let model_column = if columns.contains(&"model") {
        "model"
    } else {
        "NULL"
    };
    let created = if columns.contains(&"created_at") {
        "created_at"
    } else {
        "NULL"
    };
    let forked = if columns.contains(&"forked_from_id") {
        "forked_from_id"
    } else {
        "NULL"
    };
    let top_level = if columns.contains(&"attached_thread_parent_id") {
        "AND attached_thread_parent_id IS NULL"
    } else {
        ""
    };
    let sql = format!(
        "SELECT id, updated_at, {name}, {title_column}, {preview}, {rollout_path}, {model_column}, {created}, {forked}
         FROM threads WHERE archived = 0 AND cwd = ?1 AND length(id) = 36
         AND source IN ('cli', 'vscode', 'appServer', 'app_server', 'exec') {top_level}
         ORDER BY updated_at DESC, id DESC LIMIT 100"
    );
    ensure!(!cancel(), "已取消");
    let mut query = db.prepare(&sql)?;
    let mut rows = query.query([cwd])?;
    let mut history = Vec::new();
    loop {
        ensure!(!cancel(), "已取消");
        let Some(row) = rows.next()? else { break };
        let (Ok(id), Ok(updated)) = (row.get::<_, String>(0), row.get::<_, i64>(1)) else {
            continue;
        };
        if !uuid::Uuid::parse_str(&id).is_ok_and(|id| !id.is_nil()) {
            continue;
        }
        let title = (2..=4)
            .filter_map(|i| row.get_ref(i).ok()?.as_str().ok())
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or("新会话")
            .replace(['\n', '\r'], " ");
        let mut metadata = Metadata::new();
        metadata.insert("cwd".into(), json!(cwd));
        // Match the Swift snapshot's Date reference epoch (2001-01-01).
        metadata.insert(
            "updatedAt".into(),
            json!(updated.saturating_sub(978_307_200)),
        );
        if let Ok(path) = row.get::<_, Option<String>>(5)
            && let Some(path) = path.filter(|path| !path.is_empty())
        {
            metadata.insert("rolloutPath".into(), json!(path));
        }
        if let Ok(model) = row.get::<_, Option<String>>(6)
            && let Some(model) = model.filter(|model| !model.is_empty())
        {
            metadata.insert("model".into(), json!(model));
        }
        if let Ok(created) = row.get::<_, i64>(7) {
            metadata.insert(
                "createdAt".into(),
                json!(created.saturating_sub(978_307_200)),
            );
        }
        if let Ok(parent) = row.get::<_, String>(8)
            && !parent.is_empty()
        {
            metadata.insert("forkedFromID".into(), json!(parent));
        }
        history.push(History {
            id,
            title,
            metadata,
        });
    }
    ensure!(!cancel(), "已取消");
    Ok(history)
}

/// Aggregate rollout JSONL files in workbench-core and return a compact list
/// for the usage dashboard. The request uses the same byte-count-prefixed
/// protocol as the Swift dashboard and is bounded before starting the parser.
pub fn rollout_usage(
    projects: &[(PathBuf, Vec<History>)],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<RolloutUsageEntry>> {
    rollout_usage_mode(projects, cancel, false)
}

/// Read the active conversation's latest usage while bounding work on large
/// rollout files. The complete dashboard continues to use `rollout_usage`.
pub fn rollout_usage_latest(
    projects: &[(PathBuf, Vec<History>)],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<RolloutUsageEntry>> {
    rollout_usage_mode(projects, cancel, true)
}

const CLAUDE_LINE_LIMIT: usize = 2 * 1024 * 1024;

fn claude_projects_dir() -> Option<PathBuf> {
    let home = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|value| PathBuf::from(value).join(".claude")))?;
    home.is_absolute().then(|| home.join("projects"))
}

fn claude_project_key(project: &Path) -> Option<String> {
    let path = project.canonicalize().ok()?;
    let path = path.to_str()?;
    Some(path.replace('/', "-"))
}

fn read_bounded_jsonl_line(
    reader: &mut BufReader<File>,
    line: &mut Vec<u8>,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<bool>> {
    line.clear();
    let mut too_long = false;
    loop {
        if cancel() {
            anyhow::bail!("已取消");
        }
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return Ok((!line.is_empty()).then_some(!too_long));
        }
        if let Some(end) = buffer.iter().position(|byte| *byte == b'\n') {
            if !too_long {
                if line.len().saturating_add(end) <= CLAUDE_LINE_LIMIT {
                    line.extend_from_slice(&buffer[..end]);
                } else {
                    too_long = true;
                }
            }
            reader.consume(end + 1);
            return Ok(Some(!too_long));
        }
        if !too_long {
            if line.len().saturating_add(buffer.len()) <= CLAUDE_LINE_LIMIT {
                line.extend_from_slice(buffer);
            } else {
                too_long = true;
            }
        }
        let consumed = buffer.len();
        reader.consume(consumed);
    }
}

fn claude_entry(path: &Path, cancel: &dyn Fn() -> bool) -> Result<Option<RolloutUsageEntry>> {
    use std::os::unix::fs::OpenOptionsExt;
    let metadata = path.symlink_metadata()?;
    ensure!(metadata.file_type().is_file(), "Claude 会话必须是普通文件");
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    ensure!(file.metadata()?.is_file(), "Claude 会话必须是普通文件");
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = Vec::with_capacity(64 * 1024);
    let mut responses = BTreeMap::<String, RolloutUsageSample>::new();
    let mut model_dates = BTreeMap::<String, f64>::new();
    loop {
        let Some(valid) = read_bounded_jsonl_line(&mut reader, &mut line, cancel)? else {
            break;
        };
        if !valid || line.is_empty() {
            continue;
        }
        let Ok(row) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if row.get("type").and_then(Value::as_str) != Some("assistant")
            || row.get("isSidechain").and_then(Value::as_bool) == Some(true)
            || row.get("isMeta").and_then(Value::as_bool) == Some(true)
            || row
                .get("parent_tool_use_id")
                .is_some_and(|value| !value.is_null())
        {
            continue;
        }
        let Some(message) = row.get("message").and_then(Value::as_object) else {
            continue;
        };
        let Some(id) = message.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(model) = message
            .get("model")
            .and_then(Value::as_str)
            .filter(|model| !model.is_empty() && *model != "<synthetic>")
        else {
            continue;
        };
        let Some(usage) = message.get("usage").and_then(Value::as_object) else {
            continue;
        };
        let nonnegative = |name: &str| {
            usage
                .get(name)
                .and_then(Value::as_i64)
                .filter(|value| (0..=1_000_000_000_000_000).contains(value))
        };
        let regular = nonnegative("input_tokens").unwrap_or(0);
        let cached = nonnegative("cache_read_input_tokens").unwrap_or(0);
        let written = nonnegative("cache_creation_input_tokens").unwrap_or(0);
        let output = nonnegative("output_tokens").unwrap_or(0);
        let total = regular
            .saturating_add(cached)
            .saturating_add(written)
            .saturating_add(output);
        if total == 0 {
            continue;
        }
        let Some(date) = row
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(|stamp| stamp.parse::<jiff::Timestamp>().ok())
            .map(|stamp| stamp.as_second() as f64)
        else {
            continue;
        };
        model_dates
            .entry(model.into())
            .and_modify(|current| *current = current.max(date))
            .or_insert(date);
        let sample = RolloutUsageSample {
            date,
            model: model.into(),
            total,
            input: Some(regular + cached + written),
            cached: Some(cached),
            written: Some(written),
            output: Some(output),
        };
        responses
            .entry(id.into())
            .and_modify(|old| {
                if old.model == sample.model {
                    old.total = old.total.max(sample.total);
                    old.input = old.input.zip(sample.input).map(|(a, b)| a.max(b));
                    old.cached = old.cached.zip(sample.cached).map(|(a, b)| a.max(b));
                    old.written = old.written.zip(sample.written).map(|(a, b)| a.max(b));
                    old.output = old.output.zip(sample.output).map(|(a, b)| a.max(b));
                    old.date = old.date.max(sample.date);
                }
            })
            .or_insert(sample);
        ensure!(responses.len() <= 4096, "Claude 会话中的请求过多");
    }
    if responses.is_empty() {
        return Ok(None);
    }
    let mut usage: Vec<_> = responses.into_values().collect();
    usage.sort_by(|left, right| left.date.total_cmp(&right.date));
    let activity = usage
        .iter()
        .map(|sample| RolloutActivityRow {
            date: sample.date,
            model: sample.model.clone(),
            turn: format!("claude-request-{}", sample.date),
        })
        .collect();
    Ok(Some(RolloutUsageEntry {
        id: format!(
            "claude:{}",
            path.file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
        ),
        activity,
        usage,
        quota_stamp: None,
        quota: Vec::new(),
        latest_model: model_dates
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(model, _)| model),
        latest_effort: None,
        latest_total: None,
        context_window: None,
        last_usage: None,
        total_usage: None,
        has_gap: false,
    }))
}

/// Read Claude Code's local request records for projects in the current shelf.
/// Claude repeats API usage in several transcript rows, so requests are keyed
/// by the server message ID and duplicate counters are merged by maximum.
pub fn claude_usage(
    projects: &[(PathBuf, Vec<History>)],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<(PathBuf, RolloutUsageEntry)>> {
    let Some(root) = claude_projects_dir() else {
        return Ok(Vec::new());
    };
    let Ok(metadata) = root.symlink_metadata() else {
        return Ok(Vec::new());
    };
    if !metadata.file_type().is_dir() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    for (project, _) in projects {
        ensure!(!cancel(), "已取消");
        let Some(key) = claude_project_key(project) else {
            continue;
        };
        let directory = root.join(key);
        let Ok(metadata) = directory.symlink_metadata() else {
            continue;
        };
        if !metadata.file_type().is_dir() {
            continue;
        }
        for (index, file) in std::fs::read_dir(&directory)?.enumerate() {
            ensure!(index < 4096, "Claude 项目中的会话文件过多");
            ensure!(!cancel(), "已取消");
            let file = file?;
            let name = file.file_name();
            if Path::new(&name).extension().and_then(|ext| ext.to_str()) != Some("jsonl")
                || !file.file_type()?.is_file()
            {
                continue;
            }
            match claude_entry(&file.path(), cancel) {
                Ok(Some(entry)) => entries.push((project.clone(), entry)),
                Ok(None) => {}
                Err(error) if error.to_string() == "已取消" => return Err(error),
                Err(_) => {}
            }
            ensure!(entries.len() <= 4096, "Claude 会话总数超出限制");
        }
    }
    Ok(entries)
}

fn activity_entry(id: String, date: f64, agent: &str) -> RolloutUsageEntry {
    RolloutUsageEntry {
        id,
        activity: vec![RolloutActivityRow {
            date,
            model: "未提供模型".into(),
            turn: format!("{agent}-activity"),
        }],
        usage: Vec::new(),
        quota_stamp: None,
        quota: Vec::new(),
        latest_model: None,
        latest_effort: None,
        latest_total: None,
        context_window: None,
        last_usage: None,
        total_usage: None,
        has_gap: false,
    }
}

fn cursor_root() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| home.join(".cursor/chats"))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
}

fn read_small_json(path: &Path, limit: u64) -> Result<Value> {
    let metadata = path.symlink_metadata()?;
    ensure!(metadata.file_type().is_file(), "Agent 元数据必须是普通文件");
    ensure!(metadata.len() <= limit, "Agent 元数据超出读取上限");
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    ensure!(file.metadata()?.is_file(), "Agent 元数据必须是普通文件");
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "Agent 元数据超出读取上限");
    Ok(serde_json::from_slice(&bytes)?)
}

/// Read Cursor's local session metadata. Cursor stores activity timestamps and
/// the workspace path here, but its local transcript does not expose reliable
/// per-request token counters.
pub fn cursor_usage(
    projects: &[(PathBuf, Vec<History>)],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<(PathBuf, RolloutUsageEntry)>> {
    let Some(root) = cursor_root() else {
        return Ok(Vec::new());
    };
    let Ok(metadata) = root.symlink_metadata() else {
        return Ok(Vec::new());
    };
    if !metadata.file_type().is_dir() {
        return Ok(Vec::new());
    }
    let mut canonical_projects = Vec::new();
    for (project, _) in projects {
        if let Ok(path) = project.canonicalize() {
            canonical_projects.push((path, project.clone()));
        }
    }
    let mut entries = Vec::new();
    for (workspace_index, workspace) in std::fs::read_dir(&root)?.enumerate() {
        ensure!(workspace_index < 4096, "Cursor 工作区数量超出限制");
        ensure!(!cancel(), "已取消");
        let workspace = workspace?;
        if !workspace.file_type()?.is_dir() {
            continue;
        }
        for (session_index, session) in std::fs::read_dir(workspace.path())?.enumerate() {
            ensure!(session_index < 4096, "Cursor 会话数量超出限制");
            ensure!(!cancel(), "已取消");
            let session = session?;
            if !session.file_type()?.is_dir() {
                continue;
            }
            let meta_path = session.path().join("meta.json");
            let Ok(meta) = read_small_json(&meta_path, 64 * 1024) else {
                continue;
            };
            if meta.get("hasConversation").and_then(Value::as_bool) != Some(true) {
                continue;
            }
            let Some(cwd) = meta.get("cwd").and_then(Value::as_str) else {
                continue;
            };
            let Ok(cwd) = Path::new(cwd).canonicalize() else {
                continue;
            };
            let Some((_, project)) = canonical_projects.iter().find(|(path, _)| *path == cwd)
            else {
                continue;
            };
            let Some(date) = meta
                .get("updatedAtMs")
                .or_else(|| meta.get("createdAtMs"))
                .and_then(Value::as_i64)
                .filter(|stamp| *stamp > 0)
                .map(|stamp| stamp as f64 / 1000.)
            else {
                continue;
            };
            let id = session
                .file_name()
                .to_str()
                .map(|id| format!("cursor:{id}"));
            let Some(id) = id else { continue };
            entries.push((project.clone(), activity_entry(id, date, "Cursor")));
            ensure!(entries.len() <= 16384, "Cursor 会话总数超出限制");
        }
    }
    Ok(entries)
}

fn grok_root() -> Option<PathBuf> {
    std::env::var_os("GROK_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|home| home.join(".grok")))
        .filter(|home| home.is_absolute())
        .map(|home| home.join("agent-host/sessions"))
}

/// Read Grok's session manifests. Grok stores conversation bodies in a
/// private blob format, so this reader only reports project activity and date.
pub fn grok_usage(
    projects: &[(PathBuf, Vec<History>)],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<(PathBuf, RolloutUsageEntry)>> {
    let Some(session_root) = grok_root() else {
        return Ok(Vec::new());
    };
    let Ok(metadata) = session_root.symlink_metadata() else {
        return Ok(Vec::new());
    };
    if !metadata.file_type().is_dir() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    for (project, _) in projects {
        ensure!(!cancel(), "已取消");
        let Ok(path) = project.canonicalize() else {
            continue;
        };
        let Some(path) = path.to_str() else {
            continue;
        };
        let Some(transcript_root) = session_root
            .parent()
            .map(|host| host.join("projects"))
        else {
            return Ok(Vec::new());
        };
        let transcripts = transcript_root
            .join(path.trim_start_matches('/').replace('/', "-"))
            .join("agent-transcripts");
        let Ok(metadata) = transcripts.symlink_metadata() else {
            continue;
        };
        if !metadata.file_type().is_dir() {
            continue;
        }
        for (index, directory) in std::fs::read_dir(&transcripts)?.enumerate() {
            ensure!(index < 4096, "Grok 项目中的会话过多");
            ensure!(!cancel(), "已取消");
            let directory = directory?;
            if !directory.file_type()?.is_dir() {
                continue;
            }
            let id = directory.file_name().to_string_lossy().into_owned();
            let transcript = directory.path().join(format!("{id}.jsonl"));
            let Ok(transcript_metadata) = transcript.symlink_metadata() else {
                continue;
            };
            if !transcript_metadata.file_type().is_file() || transcript_metadata.len() == 0 {
                continue;
            }
            let db_path = session_root.join(&id).join("session.sqlite");
            let Ok(db_metadata) = db_path.symlink_metadata() else {
                continue;
            };
            if !db_metadata.file_type().is_file() {
                continue;
            }
            let Ok(db) = Connection::open_with_flags(
                &db_path,
                OpenFlags::SQLITE_OPEN_READ_ONLY
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX
                    | OpenFlags::SQLITE_OPEN_NOFOLLOW,
            ) else {
                continue;
            };
            db.busy_timeout(std::time::Duration::from_millis(100))?;
            let Ok(listing) = db.query_row(
                "SELECT value FROM ItemTable WHERE key='agentHost:listingProjection'",
                [],
                |row| row.get::<_, String>(0),
            ) else {
                continue;
            };
            let Ok(listing) = serde_json::from_str::<Value>(&listing) else {
                continue;
            };
            let Some(date) = listing
                .get("updatedAtMs")
                .or_else(|| listing.get("createdAtMs"))
                .and_then(Value::as_i64)
                .filter(|stamp| *stamp > 0)
                .map(|stamp| stamp as f64 / 1000.)
            else {
                continue;
            };
            let model = db
                .query_row(
                    "SELECT value FROM ItemTable WHERE key='agentHost:turnModel'",
                    [],
                    |row| row.get::<_, String>(0),
                )
                .ok()
                .and_then(|value| serde_json::from_str::<Value>(&value).ok())
                .and_then(|value| value.get("modelId").and_then(Value::as_str).map(str::to_owned));
            let mut entry = activity_entry(format!("grok:{id}"), date, "Grok");
            if let Some(model) = model {
                entry.activity[0].model = model;
            }
            entries.push((project.clone(), entry));
            ensure!(entries.len() <= 16384, "Grok 会话总数超出限制");
        }
    }
    Ok(entries)
}

fn codebuddy_root() -> Option<PathBuf> {
    home_dir().map(|home| {
        home.join("Library/Application Support/CodeBuddy/User/globalStorage")
            .join("tencent-cloud.coding-copilot/genie-history")
    })
}

/// Read CodeBuddy's small conversation pointers. The conversation body is
/// remote and not persisted with token accounting in this index.
pub fn codebuddy_usage(
    projects: &[(PathBuf, Vec<History>)],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<(PathBuf, RolloutUsageEntry)>> {
    let Some(root) = codebuddy_root() else {
        return Ok(Vec::new());
    };
    let Ok(metadata) = root.symlink_metadata() else {
        return Ok(Vec::new());
    };
    if !metadata.file_type().is_dir() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    for (index, directory) in std::fs::read_dir(root)?.enumerate() {
        ensure!(index < 4096, "CodeBuddy 工作区数量超出限制");
        ensure!(!cancel(), "已取消");
        let directory = directory?;
        if !directory.file_type()?.is_dir() {
            continue;
        }
        let Ok(encoded) = directory.file_name().into_string() else {
            continue;
        };
        let decoded = STANDARD_NO_PAD
            .decode(encoded.as_bytes())
            .or_else(|_| STANDARD.decode(encoded.as_bytes()))
            .or_else(|_| URL_SAFE_NO_PAD.decode(encoded.as_bytes()));
        let Ok(decoded) = decoded else {
            continue;
        };
        let Ok(path) = String::from_utf8(decoded) else {
            continue;
        };
        let Ok(path) = Path::new(&path).canonicalize() else {
            continue;
        };
        let Some((project, _)) = projects.iter().find(|(project, _)| {
            project.canonicalize().ok().as_ref() == Some(&path)
        }) else {
            continue;
        };
        let current = directory.path().join("current.json");
        let Ok(value) = read_small_json(&current, 64 * 1024) else {
            continue;
        };
        let Some(id) = value.get("conversationId").and_then(Value::as_str) else {
            continue;
        };
        let Some(date) = value
            .get("lastUpdated")
            .and_then(Value::as_str)
            .and_then(|stamp| stamp.parse::<jiff::Timestamp>().ok())
            .map(|stamp| stamp.as_second() as f64)
        else {
            continue;
        };
        entries.push((
            project.clone(),
            activity_entry(format!("codebuddy:{id}"), date, "CodeBuddy"),
        ));
    }
    Ok(entries)
}

fn antigravity_root() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| home.join(".gemini/antigravity-cli/conversation_summaries.db"))
}

/// Read Antigravity's indexed conversation activity. Its local index contains
/// workspace and step totals, but no verified model token usage.
pub fn antigravity_usage(
    projects: &[(PathBuf, Vec<History>)],
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<(PathBuf, RolloutUsageEntry)>> {
    let Some(path) = antigravity_root() else {
        return Ok(Vec::new());
    };
    let Ok(metadata) = path.symlink_metadata() else {
        return Ok(Vec::new());
    };
    if !metadata.file_type().is_file() {
        return Ok(Vec::new());
    }
    let db = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    db.busy_timeout(std::time::Duration::from_millis(100))?;
    let mut canonical_projects = Vec::new();
    for (project, _) in projects {
        if let Ok(path) = project.canonicalize() {
            canonical_projects.push((path, project.clone()));
        }
    }
    let mut statement = db.prepare(
        "SELECT conversation_id, CAST(strftime('%s', last_modified_time) AS INTEGER), workspace_uris \
         FROM conversation_summaries WHERE step_count > 0 ORDER BY last_modified_time DESC LIMIT 16384",
    )?;
    let mut rows = statement.query([])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        ensure!(!cancel(), "已取消");
        let id: String = row.get(0)?;
        let date: Option<i64> = row.get(1)?;
        let workspaces: String = row.get(2)?;
        let Some(date) = date.filter(|date| *date > 0) else {
            continue;
        };
        let Ok(workspaces) = serde_json::from_str::<Vec<String>>(&workspaces) else {
            continue;
        };
        for workspace in workspaces {
            let Some(uri_path) = workspace.strip_prefix("file://") else {
                continue;
            };
            let Ok(decoded) = percent_encoding::percent_decode_str(uri_path).decode_utf8() else {
                continue;
            };
            let path = Path::new(decoded.as_ref());
            let Ok(path) = path.canonicalize() else {
                continue;
            };
            if let Some((_, project)) = canonical_projects.iter().find(|(root, _)| *root == path) {
                entries.push((
                    project.clone(),
                    activity_entry(format!("antigravity:{id}"), date as f64, "Antigravity"),
                ));
                break;
            }
        }
        ensure!(entries.len() <= 16384, "Antigravity 会话总数超出限制");
    }
    Ok(entries)
}

#[cfg(test)]
#[test]
fn claude_usage_deduplicates_replayed_messages_and_skips_sidechains() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("session.jsonl");
    let mut file = File::create(&path)?;
    writeln!(
        file,
        "{}",
        json!({
            "type":"assistant",
            "timestamp":"2026-12-26T09:00:00Z",
            "message":{"id":"message-1","model":"claude-sonnet-4-5","usage":{
                "input_tokens":100,"cache_read_input_tokens":20,
                "cache_creation_input_tokens":5,"output_tokens":12
            }}
        })
    )?;
    writeln!(
        file,
        "{}",
        json!({
            "type":"assistant",
            "timestamp":"2026-12-26T09:00:01Z",
            "message":{"id":"message-1","model":"claude-sonnet-4-5","usage":{
                "input_tokens":90,"cache_read_input_tokens":20,
                "cache_creation_input_tokens":5,"output_tokens":10
            }}
        })
    )?;
    writeln!(
        file,
        "{}",
        json!({
            "type":"assistant","isSidechain":true,
            "timestamp":"2026-12-26T09:00:02Z",
            "message":{"id":"sidechain","model":"claude-sonnet-4-5","usage":{
                "input_tokens":500,"output_tokens":500
            }}
        })
    )?;
    writeln!(
        file,
        "{}",
        json!({
            "type":"assistant",
            "timestamp":"2026-12-26T09:00:03Z",
            "message":{"id":"synthetic","model":"<synthetic>","usage":{
                "input_tokens":500,"output_tokens":500
            }}
        })
    )?;
    let entry = claude_entry(&path, &|| false)?.unwrap();
    assert_eq!(entry.usage.len(), 1);
    assert_eq!(entry.usage[0].total, 137);
    assert_eq!(entry.usage[0].input, Some(125));
    assert_eq!(entry.usage[0].cached, Some(20));
    assert_eq!(entry.usage[0].written, Some(5));
    assert_eq!(entry.usage[0].output, Some(12));
    Ok(())
}

fn rollout_usage_mode(
    projects: &[(PathBuf, Vec<History>)],
    cancel: &dyn Fn() -> bool,
    latest_only: bool,
) -> Result<Vec<RolloutUsageEntry>> {
    let mut request = Vec::new();
    let mut count = 0usize;
    for (_, histories) in projects {
        for history in histories {
            if cancel() {
                return Err(anyhow::anyhow!("已取消"));
            }
            let Some(path) = history
                .metadata
                .get("rolloutPath")
                .and_then(Value::as_str)
                .filter(|path| !path.is_empty())
            else {
                continue;
            };
            if !Path::new(path).is_absolute()
                || !Path::new(path)
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file())
            {
                continue;
            }
            let parent = history.metadata.get("forkedFromID").and_then(Value::as_str);
            let created = history
                .metadata
                .get("createdAt")
                .and_then(Value::as_f64)
                .map(|v| (v + 978_307_200.).to_string())
                .unwrap_or_default();
            let fields = [
                history.id.as_str(),
                path,
                if parent.is_some() { "1" } else { "0" },
                &created,
            ];
            for field in fields {
                request.extend_from_slice(field.len().to_string().as_bytes());
                request.push(b':');
                request.extend_from_slice(field.as_bytes());
            }
            count += 1;
            ensure!(request.len() <= 2 * 1024 * 1024, "rollout 输入超出限制。");
            if count >= 1024 {
                break;
            }
        }
        if count >= 1024 {
            break;
        }
    }
    if request.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = if latest_only {
        workbench_core::rollout::run_latest_cancellable(&mut Cursor::new(request), cancel)
    } else {
        workbench_core::rollout::run_cancellable(&mut Cursor::new(request), cancel)
    }
    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    ensure!(bytes.len() <= 8 * 1024 * 1024, "rollout 输出超出限制。");
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn data_dir() -> Option<PathBuf> {
    NSUserDefaults::standardUserDefaults()
        .stringForKey(&NSString::from_str("nullwave.appDataDirectory"))
        .map(|s| PathBuf::from(s.to_string()))
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|p| PathBuf::from(p).join("Library/Application Support/Nullwave"))
        })
}

pub fn agent_paths(id: &str) -> Vec<String> {
    let key = NSString::from_str(&format!("nullwave.agent.paths.{id}"));
    NSUserDefaults::standardUserDefaults()
        .stringArrayForKey(&key)
        .map(|paths| {
            (0..paths.count())
                .map(|index| paths.objectAtIndex(index).to_string())
                .filter(|path| !path.is_empty())
                .take(7)
                .collect()
        })
        .unwrap_or_default()
}

pub fn set_agent_paths(id: &str, paths: &[String]) -> Result<()> {
    ensure!(
        id.len() <= 32 && id.bytes().all(|byte| byte.is_ascii_alphanumeric()),
        "Agent 标识无效"
    );
    ensure!(paths.len() <= 7, "最多可以添加 7 个 Agent 路径");
    let strings: Vec<_> = paths.iter().map(|path| NSString::from_str(path)).collect();
    let mut pointers: Vec<std::ptr::NonNull<NSString>> = strings
        .iter()
        .map(|string| std::ptr::NonNull::from(&**string))
        .collect();
    let array: objc2::rc::Retained<NSArray<NSString>> = if pointers.is_empty() {
        NSArray::array()
    } else {
        // SAFETY: every pointer refers to a retained NSString kept alive until the
        // immutable NSArray has copied the elements.
        unsafe {
            NSArray::arrayWithObjects_count(
                std::ptr::NonNull::new_unchecked(pointers.as_mut_ptr()),
                pointers.len(),
            )
        }
    };
    // SAFETY: NSArray and NSString are valid property-list objects retained for the call.
    unsafe {
        NSUserDefaults::standardUserDefaults().setObject_forKey(
            Some(&array),
            &NSString::from_str(&format!("nullwave.agent.paths.{id}")),
        );
    }
    Ok(())
}

pub fn add_agent_path(id: &str, path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "Agent 路径必须是绝对路径");
    let path = path.canonicalize()?;
    let metadata = std::fs::metadata(&path)?;
    ensure!(metadata.is_file(), "请选择 Agent 的可执行文件");
    use std::os::unix::fs::PermissionsExt;
    ensure!(
        metadata.permissions().mode() & 0o111 != 0,
        "所选文件不可执行"
    );
    let value = path.to_string_lossy().into_owned();
    let mut paths = agent_paths(id);
    paths.retain(|existing| existing != &value);
    paths.insert(0, value.clone());
    paths.truncate(7);
    set_agent_paths(id, &paths)?;
    set_string(&format!("nullwave.agent.path.{id}"), &value);
    Ok(path)
}

pub fn agent_scan_input(ids: &[&str]) -> Vec<u8> {
    let mut lines = Vec::new();
    for id in ids {
        let active = string(&format!("nullwave.agent.path.{id}")).or_else(|| {
            std::env::var(format!("WORKBENCH_{}_BIN", id.to_ascii_uppercase()))
                .ok()
                .filter(|path| path.starts_with('/'))
        });
        if let Some(path) = active.filter(|path| !path.contains(['\t', '\n', '\r'])) {
            lines.push(format!("{id}\tactive\t{path}"));
        }
        for path in agent_paths(id) {
            if path.starts_with('/') && !path.contains(['\t', '\n', '\r']) {
                lines.push(format!("{id}\tadded\t{path}"));
            }
        }
    }
    let mut input = lines.join("\n").into_bytes();
    input.truncate(64 * 1024);
    input
}
pub fn flag(name: &str, fallback: bool) -> bool {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str(name);
    if defaults.objectForKey(&key).is_none() {
        fallback
    } else {
        defaults.boolForKey(&key)
    }
}
pub fn set_flag(name: &str, value: bool) {
    NSUserDefaults::standardUserDefaults().setBool_forKey(value, &NSString::from_str(name))
}
pub fn integer(name: &str, fallback: usize) -> usize {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str(name);
    if defaults.objectForKey(&key).is_none() {
        fallback
    } else {
        defaults.integerForKey(&key).max(0) as usize
    }
}
pub fn number(name: &str, fallback: f32) -> f32 {
    let key = NSString::from_str(name);
    let defaults = NSUserDefaults::standardUserDefaults();
    let v = defaults.doubleForKey(&key) as f32;
    if defaults.objectForKey(&key).is_some() && v.is_finite() {
        v
    } else {
        fallback
    }
}
pub fn set_number(name: &str, value: f32) {
    NSUserDefaults::standardUserDefaults()
        .setDouble_forKey(value as f64, &NSString::from_str(name));
}
pub fn set_integer(name: &str, value: usize) {
    NSUserDefaults::standardUserDefaults().setInteger_forKey(
        value.min(isize::MAX as usize) as isize,
        &NSString::from_str(name),
    )
}
fn load<T: serde::de::DeserializeOwned>(file: &Path) -> Result<Option<T>> {
    let input = match File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    const MAX: u64 = 16 * 1024 * 1024;
    ensure!(
        input.metadata()?.is_file() && input.metadata()?.len() <= MAX,
        "工作区数据过大"
    );
    let mut data = Vec::new();
    input.take(MAX + 1).read_to_end(&mut data)?;
    ensure!(data.len() <= MAX as usize, "工作区数据过大");
    Ok(Some(serde_json::from_slice(&data)?))
}
pub fn restore(dir: &Path, enabled: bool) -> Result<Shelf> {
    let mut shelf = match load::<Shelf>(&dir.join("gpui-workspaces.json"))? {
        Some(own) => own,
        None => {
            let mut legacy = load::<Shelf>(&dir.join("workspaces.json"))?.unwrap_or_default();
            if let Some(items) = load(&dir.join("archived-projects.json"))? {
                legacy.archived_projects = Some(items)
            }
            legacy
        }
    };
    if !enabled {
        shelf.projects.clear();
        shelf.selected_project = None;
    }
    ensure!(shelf.projects.len() <= 128, "项目数量过多，保留原工作区");
    for project in shelf
        .projects
        .iter()
        .chain(shelf.archived_projects.iter().flatten())
    {
        ensure!(
            project.threads.len() <= 512
                && project.gpui_chats.len() <= 512
                && project
                    .terminals
                    .as_ref()
                    .is_none_or(|tabs| tabs.len() <= 512),
            "标签过多，保留原工作区"
        );
    }
    Ok(shelf)
}
pub fn persist(dir: &Path, shelf: Shelf) -> Result<()> {
    let bytes = serde_json::to_vec(&shelf)?;
    ensure!(bytes.len() <= 16 * 1024 * 1024, "工作区数据过大");
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!(".gpui-{}", uuid::Uuid::new_v4()));
    let mut out = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)?;
    let result = (|| -> Result<()> {
        out.write_all(&bytes)?;
        out.sync_all()?;
        std::fs::rename(&path, dir.join("gpui-workspaces.json"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollaborationTaskRow {
    pub id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub objective: String,
    pub status: String,
    pub revision: i64,
}
#[derive(Clone, Debug, Default)]
pub struct CollaborationWorkspaceData {
    pub task_cursor: Option<RoomTaskCursor>,
    pub dock: Vec<RoomRun>,
    pub tasks: Vec<workbench_core::collaboration::model::Task>,
    pub agents: Vec<Value>,
    pub task_agent_profiles: Vec<Value>,
    pub relations: Vec<Value>,
    pub messages: Vec<Value>,
    /// Bounded metadata projection for requests that belong in the workspace
    /// inbox.  Discussion messages remain full-fidelity in `messages`, while
    /// this list can cover every task without decoding large message bodies.
    pub inbox_messages: Vec<Value>,
    pub inbox_artifacts: Vec<Value>,
    pub artifacts: Vec<Value>,
    pub approvals: Vec<Value>,
    pub memories: Vec<Value>,
    pub long_term_memories: Vec<Value>,
    pub events: Vec<Value>,
    pub runs: Vec<Value>,
    pub history: Vec<Value>,
    pub plugins: Vec<Value>,
    pub templates: Vec<Value>,
    pub usage: Vec<Value>,
}

/// Aggregated usage recorded by the collaboration worker for one project.
/// Keeping this as a small owned row lets the GPUI view format metrics without
/// depending on the collaboration store's JSON representation.
#[derive(Clone, Debug, PartialEq)]
pub struct CollaborationUsageRow {
    pub metric: String,
    pub amount: f64,
    pub unit: String,
    pub exact_samples: i64,
    pub samples: i64,
}

#[derive(Clone, Debug)]
pub struct CollaborationRunStart {
    pub run_id: String,
    pub task_id: String,
    pub task_title: String,
    pub objective: String,
    pub task_kind: String,
    pub success_conditions: Vec<String>,
    pub required_artifacts: Vec<String>,
    pub workspace_mode: String,
    pub file_write_mode: String,
    pub worktree_path: Option<PathBuf>,
    pub agent_id: String,
    pub agent_name: String,
    pub agent_role: String,
    pub agent_capability: String,
    pub model: Option<String>,
    pub recent_messages: Vec<Value>,
}

pub(super) fn collaboration_store(dir: &Path) -> Result<CollaborationStore> {
    Ok(CollaborationStore::open(dir.join("collaboration.sqlite3"))?)
}

pub(super) fn collaboration_project(project: &Path) -> Result<String> {
    let root = project.canonicalize()?;
    ensure!(root.is_dir(), "项目目录不存在");
    root.to_str()
        .map(str::to_owned)
        .ok_or_else(|| anyhow::anyhow!("项目路径无效"))
}

pub fn task_row(task: &workbench_core::collaboration::model::Task) -> CollaborationTaskRow {
    CollaborationTaskRow {
        id: task.id.clone(),
        parent_id: task.parent_id.clone(),
        title: task.title.clone(),
        objective: task.objective.clone(),
        status: task.status.to_string(),
        revision: task.revision,
    }
}

pub fn collaboration_tasks(
    dir: &Path,
    project: &Path,
    cursor: &RoomTaskCursor,
) -> Result<(Vec<CollaborationTaskRow>, Option<RoomTaskCursor>)> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    let (tasks, next) = store.room_task_page(&workspace, Some(cursor), 250)?;
    Ok((tasks.iter().map(task_row).collect(), next))
}

/// Build the user-wide collaboration policy using the same keys as the SwiftUI
/// settings page. Empty or invalid budget fields mean no limit.
pub fn collaboration_policy_values() -> Value {
    fn mode(key: &str, fallback: &str) -> String {
        string(&format!("nullwave.collaboration.approval.{key}"))
            .filter(|value| matches!(value.as_str(), "allow" | "approval" | "deny"))
            .unwrap_or_else(|| fallback.to_owned())
    }
    fn limit(key: &str) -> Value {
        string(&format!("nullwave.collaboration.budget.{key}"))
            .and_then(|text| text.parse::<f64>().ok())
            .filter(|value| value.is_finite() && *value >= 0.)
            .map_or(Value::Null, |value| json!(value))
    }
    let final_confirmation = flag("nullwave.collaboration.finalConfirmation", true);
    let on_limit = string("nullwave.collaboration.budget.onLimit")
        .filter(|value| matches!(value.as_str(), "approval" | "pause" | "deny"))
        .unwrap_or_else(|| "approval".into());
    json!({
        "completion": {
            "userConfirmation": final_confirmation,
            "lowRiskAutoComplete": flag("nullwave.collaboration.autoComplete", false)
        },
        "approvals": {
            "file_write": mode("file_write", "allow"),
            "command": mode("command", "approval"),
            "network": mode("network", "approval"),
            "credential": mode("credential", "approval"),
            "external_channel": mode("external_channel", "approval"),
            "publish": mode("publish", "approval"),
            "delete": mode("delete", "approval"),
            "budget": mode("budget", "approval"),
            "conflict": mode("conflict", "approval"),
            "final_confirmation": if final_confirmation { "approval" } else { "allow" }
        },
        "shadowReview": {
            "security": flag("nullwave.collaboration.shadowReview", true),
            "release": flag("nullwave.collaboration.shadowReview", true)
        },
        "budget": {
            "modelCost": limit("modelCost"),
            "requestCount": limit("requestCount"),
            "runtimeSeconds": limit("runtimeSeconds"),
            "concurrency": limit("concurrency"),
            "toolCalls": limit("toolCalls"),
            "onLimit": on_limit
        }
    })
}

pub fn collaboration_set_policy(dir: &Path, project: &Path, values: Value) -> Result<()> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace_id = store.ensure_workspace(&project, None)?;
    policy::set(
        &mut store,
        Policy {
            workspace_id,
            project_id: None,
            task_id: None,
            agent_id: None,
            values,
            revision: 0,
        },
        "user",
    )?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_snapshot(
    dir: &Path,
    project: &Path,
    selected_task: Option<&str>,
) -> Result<CollaborationWorkspaceData> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    let (mut tasks, task_cursor) = store.room_task_page(&workspace, None, 250)?;
    let selected = if let Some(id) = selected_task {
        let mut current = Some(store.task(id)?);
        let mut visited = std::collections::HashSet::new();
        while let Some(task) = current {
            ensure!(task.workspace_id == workspace, "任务不属于当前项目");
            if visited.insert(task.id.clone()) && !tasks.iter().any(|row| row.id == task.id) {
                tasks.push(task.clone());
            }
            current = task
                .parent_id
                .as_deref()
                .filter(|parent| !visited.contains(*parent))
                .map(|parent| store.task(parent))
                .transpose()?;
        }
        Some(id.to_owned())
    } else {
        tasks.first().map(|task| task.id.clone())
    };
    fn to_values<T: Serialize>(items: Vec<T>) -> Result<Vec<Value>> {
        items
            .into_iter()
            .map(|item| Ok(serde_json::to_value(item)?))
            .collect()
    }
    let inbox_messages = store.pending_message_previews(&workspace, 5000)?;
    Ok(CollaborationWorkspaceData {
        task_cursor,
        dock: store.room_runs(&workspace)?,
        tasks,
        agents: {
            let agents = if let Some(task_id) = selected.as_deref() {
                store.list_agents_for_task(&workspace, task_id)?
            } else {
                store.list_agents(&workspace)?
            };
            agents
                .into_iter()
                .map(|agent| {
                    let agent = if let Some(task_id) = selected.as_deref() {
                        store.resolve_task_agent(&workspace, task_id, &agent.id)?
                    } else {
                        agent
                    };
                    serde_json::to_value(agent).map_err(anyhow::Error::from)
                })
                .collect::<Result<Vec<_>>>()?
        },
        task_agent_profiles: {
            let profiles = if let Some(task_id) = selected.as_deref() {
                store.list_task_agent_profiles(&workspace, task_id)?
            } else {
                Vec::new()
            };
            to_values(profiles)?
        },
        relations: store.relations(&workspace, selected.as_deref())?,
        messages: store.list_messages(&workspace, selected.as_deref(), 50, 0)?,
        inbox_messages,
        inbox_artifacts: store.room_pending_artifacts(&workspace)?,
        artifacts: store.artifacts(&workspace, selected.as_deref())?,
        approvals: store.list_approvals(&workspace, Some("pending"))?,
        memories: store.list_memories(&workspace, None)?,
        long_term_memories: store.accepted_memories(&workspace, false)?,
        events: store.room_events(&workspace)?,
        runs: store.room_history(&workspace, selected.as_deref())?,
        history: store.room_history(&workspace, None)?,
        plugins: plugin::list(&store, &workspace, selected.as_deref())?,
        templates: to_values(store.list_agent_templates(&workspace)?)?,
        usage: store.usage_summary(&workspace)?,
    })
}

/// Copy the application-owned workspace files to a new directory without
/// replacing data already present there. SQLite is copied through its backup
/// API so an active WAL is included in the snapshot.
pub fn migrate_data_directory(destination: &Path) -> Result<PathBuf> {
    ensure!(destination.is_absolute(), "应用数据目录必须是绝对路径");
    let source = data_dir().ok_or_else(|| anyhow::anyhow!("无法确定当前应用数据目录"))?;
    std::fs::create_dir_all(&source)?;
    std::fs::create_dir_all(destination)?;
    let source = std::fs::canonicalize(source)?;
    let destination = std::fs::canonicalize(destination)?;
    if source == destination {
        return Ok(destination);
    }

    const MANAGED: [(&str, Option<&str>); 5] = [
        ("gpui-workspaces.json", None),
        ("workspaces.json", Some("oneWorkspace.v1")),
        ("archived-projects.json", Some("oneArchivedProjects.v1")),
        ("scheduled-tasks.json", Some("scheduledTasks.v1")),
        ("collaboration.sqlite3", Some("collaboration.sqlite3.v1")),
    ];
    let mut pending = Vec::new();
    for (name, legacy_key) in MANAGED {
        let input = source.join(name);
        let output = destination.join(name);
        let source_exists = checked_regular_file(&input)?;
        let fallback = if source_exists {
            None
        } else {
            legacy_key.and_then(defaults_data)
        };
        let output_exists = checked_regular_file(&output)?;
        if !source_exists && fallback.is_none() {
            ensure!(
                !output_exists,
                "目标目录已有 Nullwave 数据文件 {name}，为保护原数据没有覆盖"
            );
            continue;
        }

        let staged = destination.join(format!(".nullwave-migrate-{}", uuid::Uuid::new_v4()));
        let stage_result = if name == "collaboration.sqlite3" && source_exists {
            stage_database(&input, &staged)
        } else if source_exists {
            stage_copy(&input, &staged)
        } else {
            stage_bytes(fallback.as_deref().unwrap_or_default(), &staged)
        };
        if let Err(error) = stage_result {
            let _ = std::fs::remove_file(&staged);
            cleanup_staged(&pending);
            return Err(error);
        }

        if output_exists {
            let equal = match files_equal(&staged, &output) {
                Ok(equal) => equal,
                Err(error) => {
                    let _ = std::fs::remove_file(&staged);
                    cleanup_staged(&pending);
                    return Err(error);
                }
            };
            let _ = std::fs::remove_file(&staged);
            if !equal {
                cleanup_staged(&pending);
                anyhow::bail!("目标目录已有不同的 Nullwave 数据文件 {name}，为保护原数据没有覆盖");
            }
        } else {
            pending.push((staged, output));
        }
    }

    for (staged, output) in &pending {
        if let Err(error) = std::fs::hard_link(staged, output) {
            cleanup_staged(&pending);
            return Err(error.into());
        }
        let _ = std::fs::remove_file(staged);
    }
    // SAFETY: both NSString values are property-list objects owned for the call.
    unsafe {
        NSUserDefaults::standardUserDefaults().setObject_forKey(
            Some(&NSString::from_str(&destination.to_string_lossy())),
            &NSString::from_str("nullwave.appDataDirectory"),
        );
    }
    Ok(destination)
}

const MAX_MIGRATION_FILE_BYTES: u64 = 1024 * 1024 * 1024;

fn checked_regular_file(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            ensure!(
                metadata.file_type().is_file(),
                "数据文件不是普通文件：{}",
                path.display()
            );
            ensure!(
                metadata.len() <= MAX_MIGRATION_FILE_BYTES,
                "数据文件超过迁移上限：{}",
                path.display()
            );
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn pinned_projects() -> Vec<PathBuf> {
    defaults_data("onePinnedProjects")
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default()
}

pub(super) fn set_pinned_projects(projects: &[PathBuf]) -> Result<()> {
    let data = objc2_foundation::NSData::with_bytes(&serde_json::to_vec(projects)?);
    // SAFETY: NSData is a property-list object and is retained for this call.
    unsafe {
        NSUserDefaults::standardUserDefaults()
            .setObject_forKey(Some(&data), &NSString::from_str("onePinnedProjects"));
    }
    Ok(())
}

fn defaults_data(key: &str) -> Option<Vec<u8>> {
    let value = NSUserDefaults::standardUserDefaults().dataForKey(&NSString::from_str(key))?;
    let length = value.length() as usize;
    if length as u64 > MAX_MIGRATION_FILE_BYTES {
        return None;
    }
    let mut bytes = vec![0; length];
    if length > 0 {
        let pointer = std::ptr::NonNull::new(bytes.as_mut_ptr().cast())?;
        // SAFETY: `bytes` is writable for `length` bytes and lives through the call.
        unsafe { value.getBytes_length(pointer, length) };
    }
    Some(bytes)
}

fn stage_copy(source: &Path, destination: &Path) -> Result<()> {
    let input = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(source)?;
    let metadata = input.metadata()?;
    ensure!(metadata.is_file(), "数据文件不是普通文件");
    ensure!(
        metadata.len() <= MAX_MIGRATION_FILE_BYTES,
        "数据文件超过迁移上限"
    );
    let mut output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(destination)?;
    let copied = std::io::copy(&mut input.take(MAX_MIGRATION_FILE_BYTES + 1), &mut output)?;
    ensure!(copied <= MAX_MIGRATION_FILE_BYTES, "数据文件超过迁移上限");
    output.sync_all()?;
    Ok(())
}

fn stage_bytes(bytes: &[u8], destination: &Path) -> Result<()> {
    ensure!(
        bytes.len() as u64 <= MAX_MIGRATION_FILE_BYTES,
        "数据文件超过迁移上限"
    );
    let mut output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(destination)?;
    output.write_all(bytes)?;
    output.sync_all()?;
    Ok(())
}

fn stage_database(source: &Path, destination: &Path) -> Result<()> {
    let source = Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    source.busy_timeout(std::time::Duration::from_secs(5))?;
    let mut target = Connection::open_with_flags(
        destination,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    let backup = rusqlite::backup::Backup::new(&source, &mut target)?;
    backup.run_to_completion(128, std::time::Duration::from_millis(2), None)?;
    drop(backup);
    drop(target);
    let file = File::options().read(true).write(true).open(destination)?;
    file.sync_all()?;
    Ok(())
}

fn files_equal(left: &Path, right: &Path) -> Result<bool> {
    let mut left = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(left)?;
    let mut right = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(right)?;
    if left.metadata()?.len() != right.metadata()?.len() {
        return Ok(false);
    }
    let mut left_bytes = [0; 64 * 1024];
    let mut right_bytes = [0; 64 * 1024];
    loop {
        let left_count = left.read(&mut left_bytes)?;
        let right_count = right.read(&mut right_bytes)?;
        if left_count != right_count || left_bytes[..left_count] != right_bytes[..right_count] {
            return Ok(false);
        }
        if left_count == 0 {
            return Ok(true);
        }
    }
}

fn cleanup_staged(staged: &[(PathBuf, PathBuf)]) {
    for (path, _) in staged {
        let _ = std::fs::remove_file(path);
    }
}

pub fn collaboration_create(
    dir: &Path,
    project: &Path,
    title: &str,
    objective: &str,
    kind: &str,
    success_conditions: &[String],
    required_artifacts: &[String],
    risk_level: &str,
    auto_complete_allowed: bool,
    workspace_mode: &str,
    worktree_enabled: bool,
) -> Result<String> {
    let title = title.trim();
    let objective = objective.trim();
    ensure!(
        !title.is_empty() && title.chars().count() <= 160,
        "任务标题无效"
    );
    ensure!(
        !objective.is_empty() && objective.len() <= 65_536,
        "任务目标不能为空且最多 64 KiB"
    );
    let project = collaboration_project(project)?;
    let kind = TaskKind::from_str(kind).map_err(|error| anyhow::anyhow!(error))?;
    ensure!(success_conditions.len() <= 64, "成功条件最多 64 项");
    ensure!(required_artifacts.len() <= 32, "必需产物最多 32 项");
    ensure!(risk_level.len() <= 32, "风险级别无效");
    ensure!(workspace_mode.len() <= 32, "工作区模式无效");
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    let task = store.create_task(TaskCreateInput {
        workspace_id: workspace,
        parent_id: None,
        title: title.to_owned(),
        objective: objective.to_owned(),
        kind,
        owner_agent_id: None,
        success_conditions: success_conditions.to_vec(),
        required_artifacts: required_artifacts.to_vec(),
        risk_level: risk_level.to_owned(),
        auto_complete_allowed,
        workspace_mode: workspace_mode.to_owned(),
        worktree_enabled,
        actor_id: "user".into(),
    })?;
    store.checkpoint()?;
    Ok(task.id)
}

pub fn collaboration_transition(
    dir: &Path,
    project: &Path,
    id: &str,
    status: &str,
    revision: i64,
) -> Result<()> {
    let project = collaboration_project(project)?;
    let status = TaskStatus::from_str(status).map_err(|error| anyhow::anyhow!(error))?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    let task = store.task(id)?;
    ensure!(task.workspace_id == workspace, "任务不属于当前项目");
    store.transition_task(TaskTransitionInput {
        task_id: id.into(),
        status,
        expected_revision: Some(revision),
        actor_id: "user".into(),
        reason: None,
    })?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_invite(
    dir: &Path,
    project: &Path,
    task_id: Option<&str>,
    role: &str,
    name: &str,
    capability: &str,
    model: Option<&str>,
    template_id: Option<&str>,
) -> Result<String> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    let template_model = if let Some(template_id) = template_id {
        store
            .list_agent_templates(&workspace)?
            .into_iter()
            .find(|template| template.id == template_id)
            .ok_or_else(|| anyhow::anyhow!("Agent 模板不存在"))?
            .model
    } else {
        None
    };
    let model = model.or(template_model.as_deref());
    let agent = if let Some(task_id) = task_id {
        store.create_task_agent(&workspace, task_id, role, name, capability, "user")?
    } else {
        store.create_agent(&workspace, role, name, capability, "user")?
    };
    if let Some(task_id) = task_id {
        if template_id.is_some() || model.is_some() {
            store.save_task_agent_profile(
                &workspace,
                task_id,
                &agent.id,
                role,
                name,
                capability,
                model,
                template_id,
                "user",
            )?;
        }
    }
    store.checkpoint()?;
    Ok(agent.id)
}

pub fn collaboration_save_agent_template(
    dir: &Path,
    project: &Path,
    template_id: Option<&str>,
    role: &str,
    name: &str,
    capability: &str,
    model: Option<&str>,
) -> Result<String> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    let template = store.save_agent_template(
        &workspace,
        template_id,
        role,
        name,
        capability,
        model,
        "user",
    )?;
    store.checkpoint()?;
    Ok(template.id)
}

pub fn collaboration_save_task_agent_profile(
    dir: &Path,
    project: &Path,
    task_id: &str,
    agent_id: &str,
    role: &str,
    name: &str,
    capability: &str,
    model: Option<&str>,
    template_id: Option<&str>,
) -> Result<()> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    store.save_task_agent_profile(
        &workspace,
        task_id,
        agent_id,
        role,
        name,
        capability,
        model,
        template_id,
        "user",
    )?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_reset_task_agent_profile(
    dir: &Path,
    project: &Path,
    task_id: &str,
    agent_id: &str,
) -> Result<()> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    store.clear_task_agent_profile(&workspace, task_id, agent_id, "user")?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_start_run(
    dir: &Path,
    project: &Path,
    task_id: &str,
    agent_id: Option<&str>,
) -> Result<CollaborationRunStart> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace_id = store.ensure_workspace(&project, None)?;
    plugin::ensure_builtin(&mut store, &workspace_id)?;
    let mut task = store.task(task_id)?;
    ensure!(task.workspace_id == workspace_id, "任务不属于当前项目");
    ensure!(
        matches!(
            task.status,
            TaskStatus::Planning | TaskStatus::Collaborating
        ),
        "当前任务状态不允许启动 Agent"
    );
    if task.worktree_enabled && task.worktree_path.is_none() {
        let destination = dir.join("collaboration-worktrees").join(&task.id);
        let created = workbench_core::git::create_worktree(Path::new(&project), &destination, None)
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        match store.bind_task_worktree(
            &workspace_id,
            &task.id,
            &created.to_string_lossy(),
            Some(task.revision),
            "user",
        ) {
            Ok(updated) => task = updated,
            Err(error) => {
                let _ = workbench_core::git::remove_worktree(Path::new(&project), &created, true);
                return Err(error.into());
            }
        }
    }
    if let Some(path) = task.worktree_path.as_deref() {
        ensure!(
            workbench_core::git::is_registered_worktree(Path::new(&project), Path::new(path))
                .map_err(|error| anyhow::anyhow!(error.to_string()))?,
            "任务绑定的 Worktree 已失效"
        );
    }
    let agent = if let Some(agent_id) = agent_id {
        store.resolve_task_agent(&workspace_id, task_id, agent_id)?
    } else {
        store
            .recommend_task_agent(&workspace_id, task_id)?
            .ok_or_else(|| anyhow::anyhow!("请先邀请至少一个 Agent"))?
    };
    let agent_model = store
        .list_task_agent_profiles(&workspace_id, task_id)?
        .into_iter()
        .find(|profile| profile.agent_id == agent.id)
        .and_then(|profile| profile.model);
    let recent_messages = store
        .list_messages(&workspace_id, Some(task_id), 16, 0)?
        .into_iter()
        .rev()
        .collect::<Vec<_>>();
    let effective = store.effective_policy(&workspace_id, None, Some(task_id), Some(&agent.id))?;
    let file_write_mode = effective["approvals"]["file_write"]
        .as_str()
        .unwrap_or("approval")
        .to_owned();
    let request_limit = effective["budget"]["requestCount"]
        .as_f64()
        .filter(|value| value.is_finite() && *value >= 0.);
    let concurrency_limit = effective["budget"]["concurrency"]
        .as_f64()
        .filter(|value| value.is_finite() && *value >= 0.);
    let run = store
        .start_run_with_limits(
            &workspace_id,
            task_id,
            &agent.id,
            json!({
                "objective": task.objective.clone(),
                "role": agent.role.clone(),
                "incomingMessageId": Value::Null,
                "discussion": recent_messages.iter().map(|message| json!({
                    "senderId": message["senderId"],
                    "content": message["content"].as_str().unwrap_or_default().chars().take(2048).collect::<String>()
                })).collect::<Vec<_>>()
            }),
            "user",
            request_limit,
            concurrency_limit,
        )?
        .ok_or_else(|| anyhow::anyhow!("当前预算策略阻止了新的 Agent 运行"))?;
    if task.status == TaskStatus::Planning {
        task = match store.transition_task(TaskTransitionInput {
            task_id: task.id.clone(),
            status: TaskStatus::Collaborating,
            expected_revision: Some(task.revision),
            actor_id: "user".into(),
            reason: Some("已启动 Agent 会话".into()),
        }) {
            Ok(updated) => updated,
            Err(error) => {
                let _ = store.transition_run(
                    &workspace_id,
                    &run.id,
                    RunStatus::Failed,
                    Some(json!({"error": error.to_string()})),
                    &agent.id,
                    Some("任务状态在启动期间发生变化"),
                );
                return Err(error.into());
            }
        };
    }
    store.transition_run(
        &workspace_id,
        &run.id,
        RunStatus::Running,
        None,
        &agent.id,
        Some("已开始启动原生 Agent 会话"),
    )?;
    store.checkpoint()?;
    Ok(CollaborationRunStart {
        run_id: run.id,
        task_id: task.id,
        task_title: task.title,
        objective: task.objective,
        task_kind: task.kind.as_str().to_owned(),
        success_conditions: task.success_conditions,
        required_artifacts: task.required_artifacts,
        workspace_mode: task.workspace_mode,
        file_write_mode,
        worktree_path: task.worktree_path.map(PathBuf::from),
        agent_id: agent.id,
        agent_name: agent.name,
        agent_role: agent.role,
        agent_capability: agent.capability,
        model: agent_model,
        recent_messages,
    })
}

pub fn collaboration_attach_run_session(
    dir: &Path,
    project: &Path,
    run_id: &str,
    thread_id: &str,
    agent_id: &str,
) -> Result<()> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace_id = store.ensure_workspace(&project, None)?;
    store.attach_run_session(&workspace_id, run_id, thread_id, agent_id)?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_finish_run(
    dir: &Path,
    project: &Path,
    run_id: &str,
    task_id: &str,
    status: &str,
    agent_id: &str,
    thread_id: Option<&str>,
    output: Value,
) -> Result<()> {
    let project = collaboration_project(project)?;
    let status = RunStatus::from_str(status).map_err(|error| anyhow::anyhow!(error))?;
    ensure!(
        matches!(
            status,
            RunStatus::Completed | RunStatus::Failed | RunStatus::Cancelled
        ),
        "Agent 运行结束状态无效"
    );
    let mut store = collaboration_store(dir)?;
    let workspace_id = store.ensure_workspace(&project, None)?;
    store.transition_run(
        &workspace_id,
        run_id,
        status,
        Some(output.clone()),
        agent_id,
        None,
    )?;
    if status == RunStatus::Completed
        && let Some(content) = output["text"].as_str().map(str::trim)
        && !content.is_empty()
    {
        store.create_chat_message(
            &workspace_id,
            task_id,
            agent_id,
            None,
            MessageType::Progress,
            content,
            None,
            "normal",
            None,
            &[],
            thread_id,
            json!({"runId": run_id}),
        )?;
    }
    store.checkpoint()?;
    Ok(())
}

pub(super) fn collaboration_request(
    store: &mut CollaborationStore,
    workspace: &str,
    operation: &str,
    payload: Value,
) -> Result<Value> {
    use workbench_core::collaboration::{model::SCHEMA_VERSION, protocol::Request, worker};
    let response = worker::handle_request(
        store,
        Request {
            schema_version: SCHEMA_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            workspace_id: Some(workspace.into()),
            project_path: None,
            operation: operation.into(),
            payload,
        },
    );
    if let Some(error) = response.error {
        anyhow::bail!("{}", error.message);
    }
    response
        .result
        .ok_or_else(|| anyhow::anyhow!("协作操作没有返回结果"))
}

pub fn collaboration_resolve_approval(
    dir: &Path,
    project: &Path,
    approval_id: &str,
    status: &str,
    response: Option<&str>,
) -> Result<()> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    collaboration_request(
        &mut store,
        &workspace,
        "approval.resolve",
        json!({
            "actorId":"user", "approvalId":approval_id, "status":status, "response":response
        }),
    )?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_send_message(
    dir: &Path,
    project: &Path,
    task_id: &str,
    content: &str,
    reply_to_id: Option<&str>,
    mentioned_agent_ids: &[String],
) -> Result<()> {
    ensure!(
        !content.trim().is_empty() && content.len() <= protocol::MAX_CONTENT_BYTES,
        "消息不能为空且最多 256 MiB"
    );
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    store.create_chat_message(
        &workspace,
        task_id,
        "user",
        None,
        MessageType::Progress,
        content,
        None,
        "normal",
        reply_to_id,
        mentioned_agent_ids,
        None,
        json!({}),
    )?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_messages_before(
    dir: &Path,
    project: &Path,
    task_id: &str,
    before_created_at: &str,
    before_id: &str,
) -> Result<Vec<Value>> {
    ensure!(!task_id.is_empty() && task_id.len() <= 128, "任务标识无效");
    ensure!(
        !before_created_at.is_empty() && before_created_at.len() <= 128,
        "消息时间游标无效"
    );
    ensure!(
        !before_id.is_empty() && before_id.len() <= 128,
        "消息游标无效"
    );
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    Ok(store.list_messages_before(&workspace, Some(task_id), 50, before_created_at, before_id)?)
}

pub fn collaboration_artifact_detail(
    dir: &Path,
    project: &Path,
    artifact_id: &str,
) -> Result<Value> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    Ok(store.artifact_detail(&workspace, artifact_id)?)
}

pub fn collaboration_review_artifact(
    dir: &Path,
    project: &Path,
    artifact_id: &str,
    version: i64,
    result: &str,
    comment: &str,
) -> Result<()> {
    let result = ReviewResult::from_str(result).map_err(|error| anyhow::anyhow!(error))?;
    ensure!(comment.len() <= 65_536, "评审意见最多 64 KiB");
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    store.review_artifact(&workspace, artifact_id, "user", version, result, comment)?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_resolve_memory(
    dir: &Path,
    project: &Path,
    memory_id: &str,
    status: &str,
) -> Result<()> {
    ensure!(matches!(status, "accepted" | "rejected"), "记忆状态无效");
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    store.resolve_memory(&workspace, memory_id, status, "user")?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_revoke_memory(dir: &Path, project: &Path, memory_id: &str) -> Result<()> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    store.revoke_memory(&workspace, memory_id, "user")?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_set_plugin_enabled(
    dir: &Path,
    project: &Path,
    plugin_id: &str,
    enabled: bool,
) -> Result<()> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    plugin::set_enabled(&mut store, &workspace, plugin_id, enabled, "user")?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_configure_task_plugin(
    dir: &Path,
    project: &Path,
    task_id: &str,
    plugin_id: &str,
    enabled: bool,
    capabilities: Vec<String>,
) -> Result<()> {
    ensure!(capabilities.len() <= 128, "能力数量超过上限");
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    plugin::configure_task(
        &mut store,
        &workspace,
        task_id,
        plugin_id,
        enabled,
        capabilities,
        "user",
    )?;
    store.checkpoint()?;
    Ok(())
}

pub fn collaboration_rollback_plugin(dir: &Path, project: &Path, plugin_id: &str) -> Result<()> {
    let project = collaboration_project(project)?;
    let mut store = collaboration_store(dir)?;
    let workspace = store.ensure_workspace(&project, None)?;
    plugin::rollback(&mut store, &workspace, plugin_id, None, "user")?;
    store.checkpoint()?;
    Ok(())
}

/// Return usage totals for the exact canonical project path.
///
/// This function is intended to run on GPUI's background executor. It opens
/// the collaboration database only for the duration of the query and caps the
/// result in the core store's grouped query. An installation with no database
/// has no usage to report and returns an empty list.
#[cfg(test)]
pub fn collaboration_usage(dir: &Path, project: &Path) -> Result<Vec<CollaborationUsageRow>> {
    let db = dir.join("collaboration.sqlite3");
    if !db.try_exists()? {
        return Ok(Vec::new());
    }
    let project = collaboration_project(project)?;
    let connection = Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    connection.busy_timeout(std::time::Duration::from_millis(100))?;
    let Some(workspace) = connection
        .query_row(
            "SELECT id FROM workspaces WHERE project_path=?1",
            [project.as_str()],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(Vec::new());
    };
    let mut query = connection.prepare(
        "SELECT metric, SUM(amount), unit,
                SUM(CASE WHEN exact=1 THEN 1 ELSE 0 END), COUNT(*)
         FROM usage WHERE workspace_id=?1
         GROUP BY metric, unit ORDER BY metric",
    )?;
    let rows = query.query_map([workspace], |row| {
        Ok(CollaborationUsageRow {
            metric: row.get(0)?,
            amount: row.get(1)?,
            unit: row.get(2)?,
            exact_samples: row.get(3)?,
            samples: row.get(4)?,
        })
    })?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

#[test]
fn collaboration_usage_is_scoped_to_the_canonical_project() -> Result<()> {
    let home = tempfile::tempdir()?;
    let home = home.path().canonicalize()?;
    let first = home.join("first");
    let second = home.join("second");
    std::fs::create_dir_all(&first)?;
    std::fs::create_dir_all(&second)?;
    let db = home.join("collaboration.sqlite3");
    let mut store = CollaborationStore::open(&db)?;
    let workspace = store.ensure_workspace(&first.canonicalize()?.to_string_lossy(), None)?;
    store.record_usage(
        Usage {
            workspace_id: workspace,
            task_id: None,
            run_id: None,
            metric: "model_tokens".into(),
            amount: 123.0,
            unit: "tokens".into(),
            source: "test".into(),
            exact: true,
            idempotency_key: None,
            created_at: "1Z".into(),
        },
        "test",
    )?;
    drop(store);
    let rows = collaboration_usage(&home, &first)?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].metric, "model_tokens");
    assert_eq!(rows[0].amount, 123.0);
    assert_eq!(rows[0].unit, "tokens");
    assert_eq!(rows[0].exact_samples, 1);
    assert!(collaboration_usage(&home, &second)?.is_empty());
    Ok(())
}

#[test]
fn collaboration_agent_run_keeps_task_scope_and_publishes_completion() -> Result<()> {
    let home = tempfile::tempdir()?;
    let home = home.path().canonicalize()?;
    let project = home.join("project");
    std::fs::create_dir_all(&project)?;
    let task_id = collaboration_create(
        &home,
        &project,
        "Rust work",
        "Complete one collaboration run",
        "exploration",
        &[],
        &[],
        "normal",
        false,
        "shared_write",
        false,
    )?;
    let template_id = collaboration_save_agent_template(
        &home,
        &project,
        None,
        "开发",
        "Parity Agent",
        "Rust UI implementation",
        Some("gpt-5-codex"),
    )?;
    let agent_id = collaboration_invite(
        &home,
        &project,
        Some(&task_id),
        "开发",
        "Parity Agent",
        "Rust UI implementation",
        None,
        Some(&template_id),
    )?;
    let second_agent_id = collaboration_invite(
        &home,
        &project,
        Some(&task_id),
        "审查",
        "Parity Reviewer",
        "Review the Rust UI behavior",
        None,
        Some(&template_id),
    )?;
    let mentioned_agent_ids = vec![agent_id.clone(), second_agent_id.clone()];
    collaboration_send_message(
        &home,
        &project,
        &task_id,
        "请 @Parity Agent 完成第一次检查。",
        None,
        &mentioned_agent_ids,
    )?;
    let run = collaboration_start_run(&home, &project, &task_id, Some(&agent_id))?;
    assert_eq!(run.task_id, task_id);
    assert_eq!(run.model.as_deref(), Some("gpt-5-codex"));
    assert_eq!(run.agent_id, agent_id);
    assert!(run.worktree_path.is_none());
    assert_eq!(run.agent_name, "Parity Agent");

    let thread_id = uuid::Uuid::new_v4().to_string();
    collaboration_attach_run_session(&home, &project, &run.run_id, &thread_id, &run.agent_id)?;
    collaboration_finish_run(
        &home,
        &project,
        &run.run_id,
        &run.task_id,
        "completed",
        &run.agent_id,
        Some(&thread_id),
        json!({"text": "实现并检查完成。"}),
    )?;

    let snapshot = collaboration_snapshot(&home, &project, Some(&task_id))?;
    assert_eq!(snapshot.agents.len(), 2);
    assert!(snapshot.agents.iter().any(|agent| agent["id"] == agent_id));
    assert!(
        snapshot
            .agents
            .iter()
            .any(|agent| agent["name"] == "Parity Agent")
    );
    assert_eq!(snapshot.task_agent_profiles.len(), 2);
    assert_eq!(run.recent_messages.len(), 1);
    assert_eq!(snapshot.runs.len(), 1);
    assert_eq!(snapshot.runs[0]["status"], "completed");
    assert_eq!(snapshot.runs[0]["input"]["sessionThreadId"], thread_id);
    assert_eq!(snapshot.messages.len(), 2);
    let incoming = snapshot
        .messages
        .iter()
        .find(|message| message["senderId"] == "user")
        .unwrap();
    assert_eq!(incoming["mentionedAgentIds"].as_array().unwrap().len(), 2);
    assert!(
        incoming["mentionedAgentIds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == &agent_id)
    );
    assert!(
        incoming["mentionedAgentIds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == &second_agent_id)
    );
    let completion = snapshot
        .messages
        .iter()
        .find(|message| message["senderId"].as_str() == Some(run.agent_id.as_str()))
        .unwrap();
    assert_eq!(completion["content"], "实现并检查完成。");
    let completion_id = completion["id"].as_str().unwrap().to_owned();
    collaboration_send_message(
        &home,
        &project,
        &task_id,
        "已核对，谢谢。",
        Some(&completion_id),
        &[],
    )?;
    let snapshot = collaboration_snapshot(&home, &project, Some(&task_id))?;
    let reply = snapshot
        .messages
        .iter()
        .find(|message| message["content"] == "已核对，谢谢。")
        .unwrap();
    assert_eq!(reply["replyToId"], completion_id);
    Ok(())
}
#[test]
fn collaboration_message_history_pages_back_without_gaps_or_duplicates() -> Result<()> {
    let home = tempfile::tempdir()?;
    let home = home.path().canonicalize()?;
    let project = home.join("project");
    std::fs::create_dir_all(&project)?;
    let task_id = collaboration_create(
        &home,
        &project,
        "Message history",
        "Load older messages from the channel",
        "exploration",
        &[],
        &[],
        "normal",
        false,
        "shared_write",
        false,
    )?;
    for index in 0..61 {
        collaboration_send_message(
            &home,
            &project,
            &task_id,
            &format!("message-{index:02}"),
            None,
            &[],
        )?;
    }
    let first_page = collaboration_snapshot(&home, &project, Some(&task_id))?;
    assert_eq!(first_page.messages.len(), 50);
    assert_eq!(first_page.messages[0]["content"], "message-60");
    assert_eq!(first_page.messages[49]["content"], "message-11");
    let cursor = &first_page.messages[49];
    let older = collaboration_messages_before(
        &home,
        &project,
        &task_id,
        cursor["createdAt"].as_str().unwrap(),
        cursor["id"].as_str().unwrap(),
    )?;
    assert_eq!(older.len(), 11);
    assert_eq!(older[0]["content"], "message-10");
    assert_eq!(older[10]["content"], "message-00");
    Ok(())
}

#[test]
fn collaboration_message_accepts_a_body_larger_than_64_mib() -> Result<()> {
    let home = tempfile::tempdir()?;
    let home = home.path().canonicalize()?;
    let project = home.join("project");
    std::fs::create_dir_all(&project)?;
    let task_id = collaboration_create(
        &home,
        &project,
        "Large message",
        "Keep the full collaboration message available for rendering",
        "exploration",
        &[],
        &[],
        "normal",
        false,
        "shared_write",
        false,
    )?;
    let content = format!("# header\n{}", "🙂table | value\n".repeat(4_000_000));
    assert!(content.len() > 64 * 1024 * 1024);
    collaboration_send_message(&home, &project, &task_id, &content, None, &[])?;
    let snapshot = collaboration_snapshot(&home, &project, Some(&task_id))?;
    assert_eq!(snapshot.messages.len(), 1);
    assert_eq!(
        snapshot.messages[0]["content"].as_str(),
        Some(content.as_str())
    );
    Ok(())
}

#[test]
fn history_filters_the_latest_database_by_exact_project() -> Result<()> {
    let home = tempfile::tempdir()?;
    let home = home.path().canonicalize()?;
    let project = home.join("项目 '%_");
    let child = project.join("sub");
    std::fs::create_dir_all(&child)?;
    assert!(read_history(&home, &project, &|| false)?.is_empty());
    assert!(read_history(&home, &home.join("missing"), &|| false).is_err());
    std::fs::write(home.join("state_9.sqlite"), b"old")?;
    std::os::unix::fs::symlink(home.join("state_9.sqlite"), home.join("state_11.sqlite"))?;
    let db = Connection::open(home.join("state_10.sqlite"))?;
    db.execute_batch(
        "CREATE TABLE threads (id TEXT, cwd TEXT, archived INTEGER, source TEXT,
            updated_at INTEGER, name TEXT, title TEXT, preview TEXT, attached_thread_parent_id TEXT);",
    )?;
    for (time, root, archived, source, parent) in [
        (1, &project, 0, "cli", None),
        (2, &project, 0, "vscode", None),
        (3, &child, 0, "cli", None),
        (4, &project, 1, "cli", None),
        (5, &project, 0, "subagent", None),
        (6, &project, 0, "exec", Some("parent")),
        (7, &project, 0, "appServer", None),
    ] {
        let id = if time == 7 {
            "z".repeat(36)
        } else {
            uuid::Uuid::new_v4().to_string()
        };
        let name = if time == 1 { "  用户标题  " } else { "" };
        db.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3, ?4, ?5, ?6, ' ', '预览', ?7)",
            rusqlite::params![
                id,
                root.to_str(),
                archived,
                source,
                978_307_200 + time,
                name,
                parent
            ],
        )?;
    }
    let rows = read_history(&home, &project, &|| false)?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].title, "预览");
    assert_eq!(rows[0].metadata["updatedAt"], 2);
    assert_eq!(rows[1].title, "用户标题");
    assert_eq!(rows[1].metadata["cwd"], json!(project));
    Ok(())
}

#[test]
fn history_bounds_and_cancellation_on_an_older_index() -> Result<()> {
    let home = tempfile::tempdir()?;
    let root = home.path().canonicalize()?;
    let db = Connection::open(root.join("state_5.sqlite"))?;
    db.execute_batch(
        "CREATE TABLE threads (id TEXT, cwd TEXT, archived INTEGER, source TEXT,
            updated_at INTEGER, title TEXT);",
    )?;
    let title = "值".repeat(1024);
    for i in 0..125 {
        db.execute(
            "INSERT INTO threads VALUES (?1, ?2, 0, 'cli', ?3, ?4)",
            rusqlite::params![
                uuid::Uuid::new_v4().to_string(),
                root.to_str(),
                978_307_200 + i,
                title
            ],
        )?;
    }
    let rows = read_history(&root, &root, &|| false)?;
    assert_eq!(rows.len(), 100);
    assert_eq!(rows[0].title.chars().count(), 160);
    assert_eq!(rows[0].metadata["updatedAt"], 124);
    assert_eq!(rows[99].metadata["updatedAt"], 25);
    let checks = std::cell::Cell::new(0);
    let result = read_history(&root, &root, &|| {
        checks.set(checks.get() + 1);
        checks.get() > 25
    });
    assert!(result.is_err_and(|error| error.to_string() == "已取消"));
    Ok(())
}

#[test]
fn independent_snapshot() -> Result<()> {
    let d = tempfile::tempdir()?;
    let p = d.path().join("workspaces.json");
    let legacy = r#"{"projects":[{"path":"/tmp","threads":["id"],"terminals":null}],"selectedProject":"/tmp"}"#;
    std::fs::write(&p, legacy)?;
    let mut shelf = restore(d.path(), true)?;
    assert_eq!(shelf.projects[0].threads, ["id"]);
    shelf.projects.clear();
    persist(d.path(), shelf)?;
    assert!(restore(d.path(), true)?.projects.is_empty());
    assert_eq!(std::fs::read_to_string(p)?, legacy);
    Ok(())
}

pub fn string(key: &str) -> Option<String> {
    NSUserDefaults::standardUserDefaults()
        .stringForKey(&NSString::from_str(key))
        .map(|s| s.to_string())
}
pub fn set_string(key: &str, value: &str) {
    // SAFETY: NSString is a property-list type. Both arguments live through the call.
    unsafe {
        NSUserDefaults::standardUserDefaults()
            .setObject_forKey(Some(&NSString::from_str(value)), &NSString::from_str(key))
    }
}

fn index_preferences(zoom: isize, width: f64) -> (u16, f32) {
    let zoom = u16::try_from(zoom)
        .ok()
        .filter(|z| super::zoom::LEVELS.contains(z))
        .unwrap_or(100);
    let width = if width.is_finite() && width > 0. {
        width.clamp(176., 540.) as f32
    } else {
        244.
    };
    (zoom, width)
}

pub fn index_layout() -> (u16, f32) {
    let defaults = NSUserDefaults::standardUserDefaults();
    index_preferences(
        defaults.integerForKey(&NSString::from_str("nullwave.indexZoomPercent")),
        defaults.doubleForKey(&NSString::from_str("nullwave.projectIndexWidth")),
    )
}

pub fn set_index_zoom(value: u16) {
    NSUserDefaults::standardUserDefaults().setInteger_forKey(
        value as isize,
        &NSString::from_str("nullwave.indexZoomPercent"),
    );
}

pub fn set_index_width(value: f32) {
    NSUserDefaults::standardUserDefaults().setDouble_forKey(
        value.into(),
        &NSString::from_str("nullwave.projectIndexWidth"),
    );
}

#[test]
fn index_defaults_and_bounds() {
    assert_eq!(index_preferences(0, 0.), (100, 244.));
    assert_eq!(index_preferences(-1, f64::NAN), (100, 244.));
    assert_eq!(index_preferences(999, f64::INFINITY), (100, 244.));
    assert_eq!(index_preferences(85, 100.), (85, 176.));
    assert_eq!(index_preferences(115, 347.5), (115, 347.5));
    assert_eq!(index_preferences(130, 660.), (130, 540.));
}
